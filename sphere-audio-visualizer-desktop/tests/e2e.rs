//! End to end test: exports a video of a generated test tone with the real
//! application binary, extracts frames from it and compares them with the
//! reference images in `tests/e2e/`.
//!
//! Set `E2E_BLESS=1` to overwrite the references with the rendered frames.
//! The rendered frames, and a diff image for every mismatch, are written to
//! `target/e2e/<visualizer>/`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use image::RgbImage;

/// The lowest accepted similarity, 1.0 means identical. Leaves room for the
/// differences between GPU drivers.
const MIN_SIMILARITY: f64 = 0.98;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FRAME_RATE: u32 = 30;
/// Frames of the 2 second video to compare.
const FRAMES: [u32; 3] = [15, 30, 59];

/// A 60 Hz tone under an exponential sweep from 40 Hz to 16 kHz, so the
/// low bands are always active while the sweep runs through all others.
const TEST_TONE: &str =
    "aevalsrc='0.4*sin(2*PI*60*t)+0.4*sin(2*PI*40*2/log(400)*(pow(400,t/2)-1))':s=44100:d=2";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The ffmpeg the application uses: from `$FFMPEG_DIR` (set by `cargo xtask`)
/// or from the `PATH`.
fn ffmpeg() -> Command {
    let file = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("FFMPEG_DIR")
        .map(|dir| PathBuf::from(dir).join(&file))
        .unwrap_or_else(|| file.into());
    let mut command = Command::new(path);
    command.args(["-hide_banner", "-nostdin", "-v", "error", "-y"]);
    command
}

fn run(command: &mut Command) {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("failed to start {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?} failed with {}:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn e2e(visualizer: &str) {
    let root = workspace_root();
    let out = root.join("target").join("e2e").join(visualizer);
    let references = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("e2e");
    let bless = std::env::var_os("E2E_BLESS").is_some_and(|value| value != "0");

    if out.exists() {
        fs::remove_dir_all(&out).unwrap();
    }
    fs::create_dir_all(&out).unwrap();

    let input = out.join("input.wav");
    run(ffmpeg().args(["-f", "lavfi", "-i", TEST_TONE]).arg(&input));

    let video = out.join("video.mkv");
    run(
        Command::new(env!("CARGO_BIN_EXE_sphere-audio-visualizer-desktop"))
            // settings.toml is looked up in the working directory.
            .current_dir(&root)
            .arg("export")
            .arg(&input)
            .arg(&video)
            .args(["--visualizer", visualizer])
            .args(["--encoding", "FFV1 + FLAC (MKV, lossless)"])
            .args([
                "--width",
                &WIDTH.to_string(),
                "--height",
                &HEIGHT.to_string(),
            ])
            .args(["--frame-rate", &FRAME_RATE.to_string()]),
    );

    let mut failures = Vec::new();
    for frame in FRAMES {
        let dir = out.join(format!("frame_{frame}"));
        fs::create_dir_all(&dir).unwrap();
        let actual_path = dir.join("actual.png");
        run(ffmpeg()
            .arg("-i")
            .arg(&video)
            .args(["-vf", &format!("select=eq(n\\,{frame})"), "-frames:v", "1"])
            .arg(&actual_path));

        let reference_path = references.join(format!("{visualizer}_{frame}.png"));
        if bless {
            fs::create_dir_all(&references).unwrap();
            fs::copy(&actual_path, &reference_path).unwrap();
            continue;
        }

        let Ok(reference) = image::open(&reference_path) else {
            failures.push(format!(
                "frame {frame}: no reference {}, run with E2E_BLESS=1 to create it",
                reference_path.display()
            ));
            continue;
        };
        let reference: RgbImage = reference.into_rgb8();
        let actual: RgbImage = image::open(&actual_path).unwrap().into_rgb8();

        let similarity = match image_compare::rgb_hybrid_compare(&reference, &actual) {
            Ok(similarity) => similarity,
            Err(error) => {
                failures.push(format!("frame {frame}: {error}"));
                continue;
            }
        };
        if similarity.score < MIN_SIMILARITY {
            reference.save(dir.join("reference.png")).unwrap();
            similarity
                .image
                .to_color_map()
                .save(dir.join("diff.png"))
                .unwrap();
            failures.push(format!(
                "frame {frame}: similarity {:.4} < {MIN_SIMILARITY}, see {}",
                similarity.score,
                dir.display()
            ));
        } else {
            eprintln!(
                "{visualizer} frame {frame}: similarity {:.4}",
                similarity.score
            );
        }
    }

    assert!(
        failures.is_empty(),
        "{visualizer} differs from the references:\n{}",
        failures.join("\n")
    );
}

#[test]
fn raytracer() {
    e2e("raytracer");
}

#[test]
fn metaballs() {
    e2e("metaballs");
}
