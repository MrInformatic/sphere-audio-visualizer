//! Project automation: fetches the static FFmpeg executable the desktop app runs, runs cargo
//! with it in the environment and packages the desktop app together with it.

use std::{
    env,
    ffi::OsString,
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

const FFMPEG_VERSION: &str = "9.1";
const DESKTOP_PACKAGE: &str = "sphere-audio-visualizer-desktop";

#[derive(Parser)]
#[command(about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Fetch the static ffmpeg executable into target/ffmpeg (no-op when already up to date)
    Ffmpeg {
        /// Rust target triple to fetch FFmpeg for (defaults to the host)
        #[arg(long)]
        target: Option<String>,
    },
    /// Build the desktop app in release mode and assemble it with ffmpeg in dist/<name>
    Package {
        /// Rust target triple to build for (defaults to the host)
        #[arg(long)]
        target: Option<String>,
        /// Name of the directory created in dist/
        #[arg(long)]
        name: String,
    },
    /// Any other command is passed to cargo with the project-local ffmpeg in the environment,
    /// e.g. `cargo xtask build`, `cargo xtask run --release -p sphere-audio-visualizer-desktop`
    #[command(external_subcommand)]
    Cargo(Vec<OsString>),
}

fn main() -> Result<()> {
    let root = workspace_root();
    match Cli::parse().command {
        Cmd::Ffmpeg { target } => {
            Ffmpeg::fetch(&root, &Platform::new(target)?)?;
        }
        Cmd::Package { target, name } => package(&root, target, &name)?,
        Cmd::Cargo(args) => {
            let target = args.iter().enumerate().find_map(|(i, arg)| {
                let arg = arg.to_string_lossy();
                match arg.strip_prefix("--target") {
                    Some("") => args.get(i + 1).map(|t| t.to_string_lossy().into_owned()),
                    Some(rest) => rest.strip_prefix('=').map(str::to_owned),
                    None => None,
                }
            });
            let ffmpeg = Ffmpeg::fetch(&root, &Platform::new(target)?)?;
            run(ffmpeg.cargo(&root).args(args))?;
        }
    }
    Ok(())
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("failed to start {command:?}"))?;
    if !status.success() {
        bail!("{command:?} failed with {status}");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Os {
    Linux,
    Macos,
    Windows,
}

/// The Rust target together with the matching FFmpeg build.
struct Platform {
    target: Option<String>,
    os: Os,
    /// The build variant as named by BtbN, also the directory in target/ffmpeg.
    variant: &'static str,
}

impl Platform {
    fn new(target: Option<String>) -> Result<Self> {
        let triple = target.clone().unwrap_or_else(|| {
            format!(
                "{}-{}",
                env::consts::ARCH,
                match env::consts::OS {
                    "macos" => "apple-darwin",
                    "windows" => "pc-windows-msvc",
                    _ => "unknown-linux-gnu",
                }
            )
        });
        let (os, variant) = match triple.as_str() {
            "x86_64-unknown-linux-gnu" => (Os::Linux, "linux64"),
            "aarch64-unknown-linux-gnu" => (Os::Linux, "linuxarm64"),
            // evermeet.cx only builds x86_64, arm64 Macs run it through Rosetta.
            "x86_64-apple-darwin" | "aarch64-apple-darwin" => (Os::Macos, "macos64"),
            "x86_64-pc-windows-msvc" => (Os::Windows, "win64"),
            "aarch64-pc-windows-msvc" => (Os::Windows, "winarm64"),
            other => bail!("no static FFmpeg build for target {other}"),
        };
        Ok(Self {
            target,
            os,
            variant,
        })
    }
}

/// The static `ffmpeg` executable from the builds listed on <https://ffmpeg.org/download.html>:
/// BtbN for Linux/Windows, evermeet.cx for macOS. Both are GPLv3 builds.
struct Ffmpeg {
    dir: PathBuf,
    executable: PathBuf,
    license: PathBuf,
}

impl Ffmpeg {
    fn fetch(root: &Path, platform: &Platform) -> Result<Self> {
        let dir = root.join("target").join("ffmpeg").join(platform.variant);
        let ffmpeg = Self {
            executable: dir.join(exe_name("ffmpeg", platform.os)),
            license: dir.join("COPYING.GPLv3"),
            dir,
        };
        let stamp = ffmpeg.dir.join(".xtask-version");
        if fs::read_to_string(&stamp).is_ok_and(|s| s == FFMPEG_VERSION) {
            return Ok(ffmpeg);
        }
        if ffmpeg.dir.exists() {
            fs::remove_dir_all(&ffmpeg.dir)?;
        }
        fs::create_dir_all(&ffmpeg.dir)?;

        let url = match platform.os {
            Os::Macos => format!("https://evermeet.cx/ffmpeg/ffmpeg-{FFMPEG_VERSION}.zip"),
            os => format!(
                "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-n{FFMPEG_VERSION}-latest-{}-gpl-{FFMPEG_VERSION}.{}",
                platform.variant,
                if os == Os::Windows { "zip" } else { "tar.xz" },
            ),
        };
        let archive = ffmpeg.dir.join(url.rsplit('/').next().unwrap());
        download(&url, &archive)?;
        extract(&archive, &ffmpeg.executable)?;
        fs::remove_file(archive)?;
        set_executable(&ffmpeg.executable)?;

        download(
            &format!(
                "https://raw.githubusercontent.com/FFmpeg/FFmpeg/n{FFMPEG_VERSION}/COPYING.GPLv3"
            ),
            &ffmpeg.license,
        )?;

        fs::write(stamp, FFMPEG_VERSION)?;
        Ok(ffmpeg)
    }

    /// `cargo` with `FFMPEG_DIR` pointing to this ffmpeg, where the desktop app looks for it.
    fn cargo(&self, root: &Path) -> Command {
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        command.current_dir(root).env("FFMPEG_DIR", &self.dir);
        command
    }
}

/// Extracts the file named like `dest` (wherever it is in the archive) from a `.zip` or
/// `.tar.xz` archive to `dest`.
fn extract(archive: &Path, dest: &Path) -> Result<()> {
    let name = dest.file_name().unwrap();
    let file = fs::File::open(archive)?;
    if archive.extension().is_some_and(|e| e == "zip") {
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_file()
                && entry
                    .enclosed_name()
                    .is_some_and(|p| p.file_name() == Some(name))
            {
                std::io::copy(&mut entry, &mut fs::File::create(dest)?)?;
                return Ok(());
            }
        }
    } else {
        let mut tar = tar::Archive::new(lzma_rust2::XzReader::new(BufReader::new(file), true));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_file() && entry.path()?.file_name() == Some(name) {
                std::io::copy(&mut entry, &mut fs::File::create(dest)?)?;
                return Ok(());
            }
        }
    }
    bail!(
        "{} not found in {}",
        name.to_string_lossy(),
        archive.display()
    )
}

fn download(url: &str, path: &Path) -> Result<()> {
    eprintln!("Downloading {url}");
    run(Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--output",
        ])
        .arg(path)
        .arg(url))
}

fn set_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn exe_name(name: &str, os: Os) -> String {
    match os {
        Os::Windows => format!("{name}.exe"),
        _ => name.to_owned(),
    }
}

fn package(root: &Path, target: Option<String>, name: &str) -> Result<()> {
    let platform = Platform::new(target)?;
    let ffmpeg = Ffmpeg::fetch(root, &platform)?;

    let mut build = ffmpeg.cargo(root);
    build.args(["build", "--release", "--package", DESKTOP_PACKAGE]);
    if let Some(target) = &platform.target {
        build.args(["--target", target]);
    }
    run(&mut build)?;

    let mut release_dir = root.join("target");
    if let Some(target) = &platform.target {
        release_dir.push(target);
    }
    release_dir.push("release");

    let dist = root.join("dist").join(name);
    if dist.exists() {
        fs::remove_dir_all(&dist)?;
    }
    let licenses = dist.join("licenses").join("ffmpeg");
    fs::create_dir_all(&licenses)?;

    copy(
        &release_dir.join(exe_name(DESKTOP_PACKAGE, platform.os)),
        &dist,
    )?;
    copy(&ffmpeg.executable, &dist)?;
    for file in ["README.md", "LICENSE.md", "settings.toml"] {
        copy(&root.join(file), &dist)?;
    }
    copy_dir(&root.join("assets"), &dist.join("assets"))?;
    copy(&ffmpeg.license, &licenses)?;

    eprintln!("Packaged into {}", dist.display());
    Ok(())
}

/// Copies `file` into `dir`.
fn copy(file: &Path, dir: &Path) -> Result<()> {
    let dest = dir.join(file.file_name().unwrap());
    fs::copy(file, &dest)
        .with_context(|| format!("failed to copy {} to {}", file.display(), dest.display()))?;
    Ok(())
}

/// Copies the contents of the directory `src` into `dest`.
fn copy_dir(src: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src).with_context(|| format!("failed to read {}", src.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            copy_dir(&path, &dest.join(path.file_name().unwrap()))?;
        } else {
            copy(&path, dest)?;
        }
    }
    Ok(())
}
