#![warn(missing_docs)]

//! This trait implements the platform specific quirks of desktop platforms.
//! If you want to configure the application look at the [`Settings`] struct
//! to asses the different options.

use std::{
    fs,
    path::PathBuf,
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, AtomicU64},
        Arc,
    },
};

use crate::ffmpeg_visualizer::{
    EncodingSettings, Export, Resulution, SystemSampleSource, URISampleSource,
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use sphere_audio_visualizer::{
    rendering::{
        wgpu::{Metaballs, OutputFormat, Raytracer},
        {MetaballsSceneConverter, RaytracerSceneConverter},
    },
    simulation::{Simulation2D, Simulation3D},
    utils::TypeMap,
    Application, ModuleManager, OfflineVisualizer, VisualizerFactory, WGPUVisualizerFactory,
};
use winit::window::Window;

type RaytracerFactory = WGPUVisualizerFactory<Simulation3D, RaytracerSceneConverter, Raytracer>;
type MetaballsFactory = WGPUVisualizerFactory<Simulation2D, MetaballsSceneConverter, Metaballs>;

pub mod ffmpeg_visualizer;

/// Stores the settings of the application
#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    /// Represents the different selectable analysis sample rates
    pub sample_rates: Vec<u64>,
    /// Represemts the default selected sample rate. Should be present in `sample_rates`.
    pub default_sample_rate: usize,
    /// Represents the different selectable frame rates
    pub frame_rates: Vec<u64>,
    /// Represents the default selected frame rate. Should be present in `frame_rates`
    pub default_frame_rate: usize,
    /// Represents the different selectable resulutions
    pub resulutions: Vec<Resulution>,
    /// Represents the default selected resulution. Should be present in `resulutions`
    pub default_resulution: usize,
    /// Represents the different selectable encodings
    pub encodings: Vec<EncodingSettings>,
    /// Represents the index of the default selected encoding. Should be between `0..encodings.len()`
    pub default_encoding: usize,
}

fn executable_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

fn settings_dirs() -> Vec<PathBuf> {
    let mut pathes = Vec::new();

    pathes.push(PathBuf::from("."));
    pathes.extend(executable_dir());

    pathes
}

fn load_settings() -> Option<Arc<Settings>> {
    settings_dirs()
        .into_iter()
        .map(|dir| dir.join("settings.toml"))
        .flat_map(fs::read_to_string)
        .flat_map(|settings| toml::from_str(&settings))
        .map(Arc::new)
        .next()
}

#[derive(Parser)]
#[command(about)]
struct Cli {
    /// Without a command the application window is opened
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Renders a video of an audio file without opening a window
    Export(ExportArgs),
}

#[derive(Args)]
struct ExportArgs {
    /// The audio file to visualize
    input: PathBuf,
    /// The video file to write, FFmpeg chooses the container by its extension
    output: PathBuf,
    /// The visualizer to render with
    #[arg(long, value_enum)]
    visualizer: VisualizerKind,
    /// The name of an encoding preset in settings.toml [default: the default preset]
    #[arg(long)]
    encoding: Option<String>,
    /// The video width in pixels [default: the default resulution]
    #[arg(long)]
    width: Option<u32>,
    /// The video height in pixels [default: the default resulution]
    #[arg(long)]
    height: Option<u32>,
    /// The video frame rate [default: the default frame rate]
    #[arg(long)]
    frame_rate: Option<u64>,
    /// The audio analysis sample rate [default: the default sample rate]
    #[arg(long)]
    sample_rate: Option<u64>,
}

#[derive(Clone, ValueEnum)]
enum VisualizerKind {
    Raytracer,
    Metaballs,
}

/// Creates an offline visualizer with the default settings.
fn offline_visualizer<F: VisualizerFactory>() -> Box<dyn OfflineVisualizer> {
    Box::new(F::new_offline(
        OutputFormat::RGBA8,
        ModuleManager::new(&mut TypeMap::new()),
    ))
}

fn export(settings: &Settings, args: ExportArgs) -> Result<(), String> {
    let encoding = match &args.encoding {
        Some(name) => settings
            .encodings
            .iter()
            .find(|encoding| &encoding.name == name)
            .ok_or_else(|| {
                let names: Vec<_> = settings.encodings.iter().map(|e| e.name.as_str()).collect();
                format!("unknown encoding {name:?}, expected one of {names:?}")
            })?,
        None => &settings.encodings[settings.default_encoding],
    };
    let default_resulution = &settings.resulutions[settings.default_resulution];
    let resulution = Resulution {
        width: args.width.unwrap_or(default_resulution.width),
        height: args.height.unwrap_or(default_resulution.height),
    };
    let visualizer = match args.visualizer {
        VisualizerKind::Raytracer => offline_visualizer::<RaytracerFactory>(),
        VisualizerKind::Metaballs => offline_visualizer::<MetaballsFactory>(),
    };

    Export::new(
        visualizer,
        &resulution,
        args.frame_rate
            .unwrap_or(settings.frame_rates[settings.default_frame_rate]),
        args.sample_rate
            .unwrap_or(settings.sample_rates[settings.default_sample_rate]),
        encoding,
        args.input,
        args.output,
    )
    .run(&AtomicU64::new(0), &AtomicBool::new(false))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let settings: Arc<Settings> = load_settings().expect("Failed to load settings");

    match cli.command {
        Some(Command::Export(args)) => {
            if let Err(error) = export(&settings, args) {
                eprintln!("Export failed: {error}");
                return ExitCode::FAILURE;
            }
        }
        None => {
            let system_sample_source = SystemSampleSource::new(settings.clone());
            let uri_sample_source = URISampleSource::new(settings);

            Application::new(Window::default_attributes())
                .with_sample_source(uri_sample_source, "File")
                .with_online_only_sample_source(system_sample_source, "System")
                .with_visualizer_configuration::<RaytracerFactory, _>("Raytracer")
                .with_visualizer_configuration::<MetaballsFactory, _>("Metaballs")
                .run();
        }
    }
    ExitCode::SUCCESS
}
