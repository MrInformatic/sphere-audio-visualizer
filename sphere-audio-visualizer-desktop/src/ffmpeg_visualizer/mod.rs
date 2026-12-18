//! Contains the implementation to harness the power of FFmpeg for the
//! Sphere Audio Visualizer. FFmpeg runs as a separate process (the static
//! executable bundled next to the application, see `cargo xtask package`),
//! raw audio samples and video frames are exchanged with it through pipes.
//! Audio input and output devices are accessed through cpal.

use std::{
    collections::VecDeque,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

pub(crate) use self::uri::Export;
pub use self::{system::*, uri::*};
use serde::{Deserialize, Serialize};

mod system;
mod uri;

/// Stores resulution settings
#[derive(Serialize, Deserialize, Clone)]
pub struct Resulution {
    /// Represents the width in pixels
    pub width: u32,
    /// Represents the height in pixels
    pub height: u32,
}

/// Stores encoding settings
#[derive(Serialize, Deserialize, Clone)]
pub struct EncodingSettings {
    /// Represents the name that is shown in the UI
    pub name: String,
    /// Represents the FFmpeg video encoder (`-c:v`)
    pub video_codec: String,
    /// Represents the FFmpeg audio encoder (`-c:a`)
    pub audio_codec: String,
    /// Represents additional FFmpeg output options, e.g. the encoder speed and quality
    #[serde(default)]
    pub args: Vec<String>,
    /// Represents the extension of the file, FFmpeg chooses the container by it
    pub extension: String,
}

/// Returns a command running the bundled `ffmpeg` executable: from `$FFMPEG_DIR`
/// (set by `cargo xtask`), next to the executable (packaged application) or
/// from the `PATH`.
fn ffmpeg() -> Command {
    let file = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("FFMPEG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.to_path_buf())),
        )
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| file.into());
    let mut command = Command::new(path);
    command.args(["-hide_banner", "-nostdin"]);
    command
}

/// Returns the duration of a media file.
fn probe_duration(path: &Path) -> Option<Duration> {
    // Without an output ffmpeg only prints the input information (and fails).
    let output = ffmpeg().arg("-i").arg(path).output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (hours, rest) = stderr
        .split_once("Duration: ")?
        .1
        .split(',')
        .next()?
        .split_once(':')?;
    let (minutes, seconds) = rest.split_once(':')?;
    let seconds = hours.trim().parse::<f64>().ok()? * 3600.0
        + minutes.parse::<f64>().ok()? * 60.0
        + seconds.parse::<f64>().ok()?;
    Some(Duration::from_secs_f64(seconds))
}

/// Spawns ffmpeg decoding the audio of `path`, starting at `seek`, to
/// interleaved f32 samples on stdout.
fn spawn_decoder(path: &Path, seek: Duration, channels: u16, sample_rate: u32) -> Child {
    ffmpeg()
        .args(["-v", "error", "-ss", &seek.as_secs_f64().to_string(), "-i"])
        .arg(path)
        // Normalizes the downmix: without it a stereo file is about 3 dB louder in mono and clips.
        .args(["-vn", "-ac", &channels.to_string(), "-rematrix_maxval", "1"])
        .args(["-ar", &sample_rate.to_string(), "-f", "f32le", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("Failed to start ffmpeg")
}

/// Reads up to `count` samples, fewer only at the end of the stream.
fn read_samples(reader: &mut impl Read, count: usize) -> std::io::Result<Vec<f32>> {
    let mut bytes = Vec::with_capacity(count * 4);
    reader.take((count * 4) as u64).read_to_end(&mut bytes)?;
    let (samples, _) = bytes.as_chunks();
    Ok(samples.iter().copied().map(f32::from_le_bytes).collect())
}

/// Decodes the audio of a file in the background, keeping a limited amount
/// of samples buffered ahead of the consumer.
struct BufferedDecoder {
    child: Child,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    finished: Arc<AtomicBool>,
}

impl BufferedDecoder {
    /// Buffers about this many seconds of audio ahead.
    const AHEAD: f64 = 0.5;

    fn new(path: &Path, seek: Duration, channels: u16, sample_rate: u32) -> Self {
        let mut child = spawn_decoder(path, seek, channels, sample_rate);
        let buffer = Arc::new(Mutex::new(VecDeque::new()));
        let finished = Arc::new(AtomicBool::new(false));

        let stdout = child.stdout.take().unwrap();
        let limit = (sample_rate as f64 * Self::AHEAD) as usize * channels as usize;
        {
            let buffer = buffer.clone();
            let finished = finished.clone();
            thread::spawn(move || Self::fill(stdout, &buffer, limit, &finished));
        }

        Self {
            child,
            buffer,
            finished,
        }
    }

    fn fill(
        mut stdout: ChildStdout,
        buffer: &Arc<Mutex<VecDeque<f32>>>,
        limit: usize,
        finished: &AtomicBool,
    ) {
        loop {
            // Only this thread holds the buffer anymore: the decoder was dropped while full.
            if Arc::strong_count(buffer) == 1 {
                return;
            }
            if buffer.lock().unwrap().len() > limit {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            match read_samples(&mut stdout, 4096) {
                Ok(samples) if !samples.is_empty() => buffer.lock().unwrap().extend(samples),
                // End of stream, or the decoder was killed.
                _ => break,
            }
        }
        finished.store(true, Ordering::Release);
    }

    /// Returns true if every sample has been decoded and consumed.
    fn eof(&self) -> bool {
        self.finished.load(Ordering::Acquire) && self.buffer.lock().unwrap().is_empty()
    }
}

impl Drop for BufferedDecoder {
    fn drop(&mut self) {
        // Ends the stream, which also ends the filling thread.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
