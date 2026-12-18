use std::{
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    SampleFormat, Stream, StreamConfig,
};
use egui::{Button, ComboBox, Grid, ProgressBar, Ui};
use rfd::FileDialog;
use sphere_audio_visualizer::{
    audio_analysis::Samples,
    rendering::wgpu::OutputFormat,
    OfflineVisualizer, {ExportProcess, Exporter, OnlineSampleSource},
};

use crate::Settings;

use super::{
    ffmpeg, probe_duration, read_samples, spawn_decoder, BufferedDecoder, EncodingSettings,
    Resulution,
};

const PLAY: &str = "▶";
const PAUSE: &str = "⏸";
const SKIP_FORWARD: &str = "⏩";
const SKIP_BACKWARD: &str = "⏪";

const SKIP: Duration = Duration::from_secs(5);

/// A [`OnlineSampleSource`] and [`Exporter`] playing and exporting a file
/// decoded by FFmpeg
pub struct URISampleSource {
    settings: Arc<Settings>,
    file_path: Option<PathBuf>,
    sample_rate_id: usize,
    frame_rate_id: usize,
    resulution_id: usize,
    encoding_id: usize,
    inner: Option<StaticURISampleSource>,
}

impl URISampleSource {
    /// Creates a new instance.
    pub fn new(settings: Arc<Settings>) -> Self {
        let sample_rate_id = settings.default_sample_rate;
        let frame_rate_id = settings.default_frame_rate;
        let resulution_id = settings.default_resulution;
        let encoding_id = settings.default_encoding;

        let mut this = Self {
            settings,
            file_path: None,
            sample_rate_id,
            frame_rate_id,
            resulution_id,
            encoding_id,
            inner: None,
        };

        this.update();

        this
    }

    fn update(&mut self) {
        // Stop the old playback before starting the new one.
        self.inner = None;
        self.inner = self.recreate_inner();
    }

    fn recreate_inner(&self) -> Option<StaticURISampleSource> {
        Some(StaticURISampleSource::new(
            self.sample_rate(),
            self.file_path.as_ref()?,
        ))
    }

    fn sample_rate(&self) -> u64 {
        self.settings.sample_rates[self.sample_rate_id]
    }

    fn frame_rate(&self) -> u64 {
        self.settings.frame_rates[self.frame_rate_id]
    }

    fn resulution(&self) -> &Resulution {
        &self.settings.resulutions[self.resulution_id]
    }

    fn encoding(&self) -> &EncodingSettings {
        &self.settings.encodings[self.encoding_id]
    }
}

impl OnlineSampleSource for URISampleSource {
    fn samples(&mut self) -> Samples<'_> {
        if let Some(inner) = &mut self.inner {
            inner.samples()
        } else {
            Samples {
                sample_rate: 44100.0,
                samples: &[],
            }
        }
    }

    fn unfocus(&mut self) {
        if let Some(inner) = &mut self.inner {
            inner.unfocus()
        }
    }

    fn focus(&mut self) {
        if let Some(inner) = &mut self.inner {
            inner.focus()
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        let mut changed = false;

        if ui.add_sized([256.0, 20.0], Button::new("Open")).clicked() {
            if let Some(file_path) = FileDialog::new().pick_file() {
                self.file_path = Some(file_path);
                changed = true;
            }
        }

        if let Some(inner) = &mut self.inner {
            if inner.eof() {
                changed = true;
            }
        }

        let old_sample_rate = self.sample_rate();

        Grid::new("Audio Sample Rate Grid")
            .num_columns(2)
            .min_col_width(72.0)
            .show(ui, |ui| {
                ui.label("Sample Rate:");

                ComboBox::from_id_salt("URI Audio Sample Rate")
                    .selected_text(format!("{} hz", old_sample_rate))
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for (id, preset) in self.settings.sample_rates.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.sample_rate_id,
                                id,
                                format!("{} hz", preset),
                            );
                        }
                    });
            });

        let position = self
            .inner
            .as_ref()
            .map(StaticURISampleSource::position)
            .unwrap_or_default();

        let duration = self
            .inner
            .as_ref()
            .and_then(StaticURISampleSource::duration)
            .filter(|duration| !duration.is_zero())
            .unwrap_or(Duration::from_secs(1));

        ui.add_enabled_ui(self.inner.is_some(), |ui| {
            ui.add(
                ProgressBar::new(position.as_secs_f32() / duration.as_secs_f32())
                    .desired_width(256.0),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_sized([80.0, 20.0], Button::new(SKIP_BACKWARD))
                    .clicked()
                {
                    if let Some(inner) = &mut self.inner {
                        inner.seek(inner.position().saturating_sub(SKIP))
                    }
                }

                let is_playing = self
                    .inner
                    .as_ref()
                    .map(StaticURISampleSource::is_playing)
                    .unwrap_or(false);

                let play_text = if is_playing { PAUSE } else { PLAY };

                if ui.add_sized([80.0, 20.0], Button::new(play_text)).clicked() {
                    if let Some(inner) = &mut self.inner {
                        inner.set_playing(!is_playing)
                    }
                }

                if ui
                    .add_sized([80.0, 20.0], Button::new(SKIP_FORWARD))
                    .clicked()
                {
                    if let Some(inner) = &mut self.inner {
                        inner.seek(inner.position().saturating_add(SKIP))
                    }
                }
            });
        });

        if changed || old_sample_rate != self.sample_rate() {
            self.update()
        }
    }
}

impl Exporter for URISampleSource {
    fn format(&self) -> OutputFormat {
        OutputFormat::RGBA8
    }

    fn can_export(&self) -> bool {
        self.file_path.is_some()
    }

    fn export(&mut self, visualizer: Box<dyn OfflineVisualizer>) -> Option<Box<dyn ExportProcess>> {
        let open_path = self.file_path.as_ref()?;
        let encoding = self.encoding();

        let mut save_path = FileDialog::new()
            .add_filter(&encoding.extension, &[&encoding.extension])
            .save_file()?;
        // The dialog does not append the extension, which FFmpeg needs to choose the container.
        if save_path.extension() != Some(encoding.extension.as_ref()) {
            let mut file = save_path.into_os_string();
            file.push(".");
            file.push(&encoding.extension);
            save_path = file.into();
        }

        let export = URIExport::new(
            visualizer,
            self.resulution(),
            self.frame_rate(),
            self.sample_rate(),
            encoding,
            open_path,
            save_path,
        );

        Some(Box::new(export))
    }

    fn ui(&mut self, ui: &mut Ui) {
        Grid::new("URI Export Settings Table")
            .num_columns(2)
            .striped(true)
            .min_col_width(72.0)
            .show(ui, |ui| {
                ui.label("Resulution:");
                let resulution = self.resulution();
                ComboBox::from_id_salt("URI Video Resulution")
                    .selected_text(format!("{}x{}", resulution.width, resulution.height))
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for (id, preset) in self.settings.resulutions.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.resulution_id,
                                id,
                                format!("{}x{}", preset.width, preset.height),
                            );
                        }
                    });
                ui.end_row();

                ui.label("Frame Rate:");
                ComboBox::from_id_salt("URI Video Frame Rate")
                    .selected_text(format!("{} hz", self.frame_rate()))
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for (id, preset) in self.settings.frame_rates.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.frame_rate_id,
                                id,
                                format!("{} hz", preset),
                            );
                        }
                    });
                ui.end_row();

                ui.label("Encoding:");
                ComboBox::from_id_salt("URI Video Encoding")
                    .selected_text(&self.encoding().name)
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for (id, preset) in self.settings.encodings.iter().enumerate() {
                            ui.selectable_value(&mut self.encoding_id, id, &preset.name);
                        }
                    });
                ui.end_row();
            });
    }
}

/// The inner implementation of the [URISampleSource]: plays a file on the
/// default output device while handing the played audio to the analysis.
pub struct StaticURISampleSource {
    state: Arc<PlaybackState>,
    _stream: Stream,
    samples: Vec<f32>,
}

/// State shared between the UI thread and the audio output callback.
struct PlaybackState {
    source: Source,
    duration: Option<Duration>,
    playing: AtomicBool,
    position: Mutex<Position>,
}

/// The file and the formats it is decoded to.
struct Source {
    path: PathBuf,
    channels: u16,
    output_sample_rate: u32,
    analysis_sample_rate: u32,
}

/// The decoders started at a seek position and how far they have been played.
struct Position {
    start: Duration,
    /// Decodes in the format of the output device.
    playback: BufferedDecoder,
    /// Decodes mono at the analysis sample rate, released in step with the playback.
    analysis: BufferedDecoder,
    played_frames: u64,
    released_samples: u64,
    released: Vec<f32>,
}

impl Source {
    fn position_at(&self, start: Duration) -> Position {
        Position {
            start,
            playback: BufferedDecoder::new(
                &self.path,
                start,
                self.channels,
                self.output_sample_rate,
            ),
            analysis: BufferedDecoder::new(&self.path, start, 1, self.analysis_sample_rate),
            played_frames: 0,
            released_samples: 0,
            released: Vec::new(),
        }
    }
}

impl PlaybackState {
    /// The audio output callback.
    fn play(&self, data: &mut [f32]) {
        if !self.playing.load(Ordering::Relaxed) {
            data.fill(0.0);
            return;
        }

        let source = &self.source;
        let channels = source.channels as usize;
        let mut position = self.position.lock().unwrap();
        let position = &mut *position;

        let played = {
            let mut buffer = position.playback.buffer.lock().unwrap();
            let available = buffer.len().min(data.len());
            let available = available - available % channels;
            for (out, sample) in data.iter_mut().zip(buffer.drain(..available)) {
                *out = sample;
            }
            data[available..].fill(0.0);
            available / channels
        };
        position.played_frames += played as u64;

        let due = position.played_frames * source.analysis_sample_rate as u64
            / source.output_sample_rate as u64;
        let mut analysis = position.analysis.buffer.lock().unwrap();
        let release = ((due - position.released_samples) as usize).min(analysis.len());
        position.released.extend(analysis.drain(..release));
        position.released_samples += release as u64;
    }
}

impl StaticURISampleSource {
    /// Creates a new instance and starts playing
    pub fn new(sample_rate: u64, path: impl AsRef<Path>) -> Self {
        let device = cpal::default_host()
            .default_output_device()
            .expect("No audio output device");
        let config = output_config(&device);

        let source = Source {
            path: path.as_ref().to_path_buf(),
            channels: config.channels,
            output_sample_rate: config.sample_rate,
            analysis_sample_rate: sample_rate as u32,
        };
        let state = Arc::new(PlaybackState {
            duration: probe_duration(&source.path),
            playing: AtomicBool::new(true),
            position: Mutex::new(source.position_at(Duration::ZERO)),
            source,
        });

        let stream = {
            let state = state.clone();
            device
                .build_output_stream(
                    config,
                    move |data: &mut [f32], _| state.play(data),
                    |error| eprintln!("Audio output error: {error}"),
                    None,
                )
                .expect("Failed to open the audio output")
        };
        stream.play().expect("Failed to start the audio output");

        Self {
            state,
            _stream: stream,
            samples: Vec::new(),
        }
    }

    /// Returns if the source is currently playing
    pub fn is_playing(&self) -> bool {
        self.state.playing.load(Ordering::Relaxed)
    }

    /// Sets the playing state of the source
    pub fn set_playing(&mut self, is_playing: bool) {
        self.state.playing.store(is_playing, Ordering::Relaxed);
    }

    /// Returns the duration of the playing track
    pub fn duration(&self) -> Option<Duration> {
        self.state.duration
    }

    /// Returns the position of the playing track
    pub fn position(&self) -> Duration {
        let position = self.state.position.lock().unwrap();
        position.start
            + Duration::from_secs_f64(
                position.played_frames as f64 / self.state.source.output_sample_rate as f64,
            )
    }

    /// Seeks to the given position
    pub fn seek(&mut self, position: Duration) {
        let position = self
            .duration()
            .map_or(position, |duration| position.min(duration));
        let restarted = self.state.source.position_at(position);
        *self.state.position.lock().unwrap() = restarted;
    }

    /// Returns true if the the whole file has been played
    pub fn eof(&mut self) -> bool {
        self.state.position.lock().unwrap().playback.eof()
    }
}

/// Selects an f32 configuration of `device` with its default channel count and sample rate.
fn output_config(device: &cpal::Device) -> StreamConfig {
    let default = device
        .default_output_config()
        .expect("Failed to query the audio output");
    if default.sample_format() == SampleFormat::F32 {
        return default.config();
    }
    device
        .supported_output_configs()
        .expect("Failed to query the audio output")
        .filter(|config| {
            config.sample_format() == SampleFormat::F32 && config.channels() == default.channels()
        })
        .find_map(|config| config.try_with_sample_rate(default.sample_rate()))
        .expect("The audio output does not support f32 samples")
        .config()
}

impl OnlineSampleSource for StaticURISampleSource {
    fn samples(&mut self) -> Samples<'_> {
        self.samples.clear();
        std::mem::swap(
            &mut self.samples,
            &mut self.state.position.lock().unwrap().released,
        );
        Samples {
            sample_rate: self.state.source.analysis_sample_rate as f64,
            samples: &self.samples,
        }
    }

    fn unfocus(&mut self) {
        self.set_playing(false);
    }

    fn focus(&mut self) {}

    fn ui(&mut self, _ui: &mut Ui) {}
}

/// An [`ExportProcess`] rendering a video of a file in the background, which
/// FFmpeg encodes and muxes with the audio of the file.
pub struct URIExport {
    name: String,
    total_frames: Option<u64>,
    frames: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl URIExport {
    /// Creates a new instance and starts the export
    pub fn new(
        visualizer: Box<dyn OfflineVisualizer>,
        resulution: &Resulution,
        frame_rate: u64,
        sample_rate: u64,
        encoding: &EncodingSettings,
        open_path: impl AsRef<Path>,
        save_path: impl AsRef<Path>,
    ) -> Self {
        let export = Export::new(
            visualizer,
            resulution,
            frame_rate,
            sample_rate,
            encoding,
            open_path,
            save_path,
        );
        let open_path = export.open_path.clone();
        let save_path = export.save_path.clone();

        let frames = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let thread = {
            let save_path = save_path.clone();
            let frames = frames.clone();
            let cancelled = cancelled.clone();
            thread::spawn(move || {
                if let Err(error) = export.run(&frames, &cancelled) {
                    eprintln!("Export of {} failed: {error}", save_path.display());
                }
            })
        };

        Self {
            name: save_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            total_frames: probe_duration(&open_path)
                .map(|duration| (duration.as_secs_f64() * frame_rate as f64).ceil() as u64),
            frames,
            cancelled,
            thread: Some(thread),
        }
    }
}

impl Drop for URIExport {
    fn drop(&mut self) {
        // A detached export would be torn down mid-frame at exit, orphaning its FFmpeg processes.
        self.cancelled.store(true, Ordering::Relaxed);
        let _ = self.thread.take().unwrap().join();
    }
}

impl ExportProcess for URIExport {
    fn progress(&self) -> Option<f64> {
        let total = self.total_frames.filter(|total| *total > 0)?;
        Some((self.frames.load(Ordering::Relaxed) as f64 / total as f64).min(1.0))
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn finished(&self) -> bool {
        self.thread.as_ref().unwrap().is_finished()
    }

    fn update(&mut self) {}
}

/// Renders a video of a file, which FFmpeg encodes and muxes with the audio
/// of the file. [`URIExport`] runs it in the background, the `export`
/// command in the foreground.
pub(crate) struct Export {
    visualizer: Box<dyn OfflineVisualizer>,
    width: u32,
    height: u32,
    frame_rate: u64,
    sample_rate: u64,
    encoding: EncodingSettings,
    open_path: PathBuf,
    save_path: PathBuf,
}

impl Export {
    pub(crate) fn new(
        visualizer: Box<dyn OfflineVisualizer>,
        resulution: &Resulution,
        frame_rate: u64,
        sample_rate: u64,
        encoding: &EncodingSettings,
        open_path: impl AsRef<Path>,
        save_path: impl AsRef<Path>,
    ) -> Self {
        Self {
            visualizer,
            width: resulution.width,
            height: resulution.height,
            frame_rate,
            sample_rate,
            encoding: encoding.clone(),
            open_path: open_path.as_ref().to_path_buf(),
            save_path: save_path.as_ref().to_path_buf(),
        }
    }

    /// Runs the export, counting the rendered frames in `frames`. Setting
    /// `cancelled` stops it after the current frame, keeping the video so far.
    pub(crate) fn run(mut self, frames: &AtomicU64, cancelled: &AtomicBool) -> Result<(), String> {
        let (width, height) = (self.width, self.height);

        let mut encoder = ffmpeg()
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{width}x{height}")])
            .args(["-framerate", &self.frame_rate.to_string()])
            .args(["-i", "pipe:0", "-i"])
            .arg(&self.open_path)
            .args(["-map", "0:v", "-map", "1:a"])
            .args(["-c:v", &self.encoding.video_codec, "-pix_fmt", "yuv420p"])
            .args(["-c:a", &self.encoding.audio_codec])
            .args(&self.encoding.args)
            .arg("-shortest")
            .arg(&self.save_path)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|error| format!("failed to start ffmpeg: {error}"))?;
        let mut video = encoder.stdin.take().unwrap();

        let mut decoder =
            spawn_decoder(&self.open_path, Duration::ZERO, 1, self.sample_rate as u32);
        let mut audio = BufReader::new(decoder.stdout.take().unwrap());

        // Writing a frame into the pipe takes about as long as rendering one, so a writer thread
        // overlaps both. Two queued frames are enough to absorb jitter without hoarding memory.
        let (queue, queued) = mpsc::sync_channel::<Vec<u8>>(2);
        let writer = thread::spawn(move || -> std::io::Result<()> {
            for frame in queued {
                video.write_all(&frame)?;
            }
            Ok(())
        });

        // Rendering consumes the queue, which ends the writer and the encoder input, so both
        // processes are waited for even if rendering fails.
        let rendered = self.render(&mut audio, queue, frames, cancelled);
        let written = writer.join().unwrap();
        let _ = decoder.kill();
        let _ = decoder.wait();
        let status = encoder.wait().map_err(|e| e.to_string())?;
        rendered?;
        if !status.success() {
            return Err(format!("ffmpeg failed with {status}"));
        }
        written.map_err(|error| format!("failed to write video frames: {error}"))
    }

    /// Renders a frame for every `frame_rate`th of a second of `audio` into `queue`.
    fn render(
        &mut self,
        audio: &mut impl Read,
        queue: mpsc::SyncSender<Vec<u8>>,
        frames: &AtomicU64,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        let (width, height) = (self.width, self.height);
        let frame_size = (width * height * 4) as usize;
        for frame in 0u64.. {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            // Integer math so the sample count per frame doesn't drift over a long track.
            let count = (frame + 1) * self.sample_rate / self.frame_rate
                - frame * self.sample_rate / self.frame_rate;
            let samples = read_samples(audio, count as usize).map_err(|e| e.to_string())?;
            if samples.is_empty() {
                break;
            }
            let rendered = self.visualizer.visualize(
                Samples {
                    sample_rate: self.sample_rate as f64,
                    samples: &samples,
                },
                width,
                height,
            );
            if rendered.data.len() != frame_size {
                return Err(format!(
                    "visualizer returned {} bytes, expected {frame_size}",
                    rendered.data.len()
                ));
            }
            if queue.send(rendered.data).is_err() {
                // The writer stopped, its error is reported by `run`.
                break;
            }
            frames.store(frame + 1, Ordering::Relaxed);
        }
        Ok(())
    }
}
