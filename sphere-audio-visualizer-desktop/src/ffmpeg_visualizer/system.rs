use std::sync::{Arc, Mutex};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    SupportedStreamConfig,
};
use egui::{ComboBox, Grid, Ui};
use sphere_audio_visualizer::{audio_analysis::Samples, OnlineSampleSource};

use crate::Settings;

/// A [`OnlineSampleSource`] capturing an audio input device
pub struct SystemSampleSource {
    settings: Arc<Settings>,
    devices: Vec<Device>,
    device_id: Option<usize>,
    sample_rate_id: usize,
    inner: Option<StaticSystemSampleSource>,
}

impl SystemSampleSource {
    /// Creates a new instance
    pub fn new(settings: Arc<Settings>) -> Self {
        let host = cpal::default_host();
        let devices: Vec<Device> = host
            .input_devices()
            .map(Iterator::collect)
            .unwrap_or_default();

        let default_id = host
            .default_input_device()
            .and_then(|device| device.id().ok());
        let device_id = devices
            .iter()
            .position(|device| device.id().ok() == default_id)
            .or((!devices.is_empty()).then_some(0));

        let sample_rate_id = settings.default_sample_rate;

        Self {
            settings,
            devices,
            device_id,
            sample_rate_id,
            inner: None,
        }
    }

    fn update(&mut self) {
        // Close the old stream before opening the new one.
        self.inner = None;
        self.inner = self.recreate_inner();
    }

    fn recreate_inner(&self) -> Option<StaticSystemSampleSource> {
        let device = &self.devices[self.device_id?];

        StaticSystemSampleSource::new(device, self.sample_rate())
            .map_err(|error| eprintln!("Failed to capture audio: {error}"))
            .ok()
    }

    fn sample_rate(&self) -> u64 {
        self.settings.sample_rates[self.sample_rate_id]
    }

    fn device_name(&self, id: usize) -> String {
        self.devices[id]
            .description()
            .map(|description| description.name().to_owned())
            .unwrap_or_default()
    }
}

impl OnlineSampleSource for SystemSampleSource {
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
        self.inner = None;
    }

    fn focus(&mut self) {
        self.update();
    }

    fn ui(&mut self, ui: &mut Ui) {
        Grid::new("System Sample Source Settings")
            .num_columns(2)
            .striped(true)
            .min_col_width(72.0)
            .show(ui, |ui| {
                let device_name = self
                    .device_id
                    .map(|id| self.device_name(id))
                    .unwrap_or_default();

                let old_device_id = self.device_id;

                ui.label("Device:");
                ComboBox::from_id_salt("System Audio Device")
                    .selected_text(device_name.chars().take(22).collect::<String>())
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for id in 0..self.devices.len() {
                            let name = self.device_name(id);
                            ui.selectable_value(&mut self.device_id, Some(id), name);
                        }
                    });
                ui.end_row();

                let old_sample_rate = self.sample_rate();

                ui.label("Sample Rate:");
                ComboBox::from_id_salt("System Audio Sample Rate")
                    .selected_text(self.sample_rate().to_string())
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
                ui.end_row();

                if old_device_id != self.device_id || old_sample_rate != self.sample_rate() {
                    self.update()
                }
            });
    }
}

struct StaticSystemSampleSource {
    _stream: Stream,
    sample_rate: f64,
    sample_buffer: Arc<Mutex<Vec<f32>>>,
    samples: Vec<f32>,
    amplification: f32,
}

impl StaticSystemSampleSource {
    /// Captures `device` mixed down to mono, at `sample_rate` if the device
    /// supports it, otherwise at its default sample rate.
    pub fn new(device: &Device, sample_rate: u64) -> Result<Self, String> {
        let config = input_config(device, sample_rate)?;
        let sample_buffer = Arc::new(Mutex::new(Vec::new()));

        let stream_config = config.config();
        let stream = match config.sample_format() {
            SampleFormat::F32 => capture::<f32>(device, stream_config, &sample_buffer),
            SampleFormat::I16 => capture::<i16>(device, stream_config, &sample_buffer),
            SampleFormat::I32 => capture::<i32>(device, stream_config, &sample_buffer),
            SampleFormat::U16 => capture::<u16>(device, stream_config, &sample_buffer),
            format => return Err(format!("unsupported sample format {format}")),
        }
        .map_err(|error| error.to_string())?;
        stream.play().map_err(|error| error.to_string())?;

        Ok(Self {
            _stream: stream,
            sample_rate: stream_config.sample_rate as f64,
            sample_buffer,
            samples: Vec::new(),
            amplification: 256.0,
        })
    }
}

/// Prefers a configuration at `sample_rate`, f32 over other sample formats.
fn input_config(device: &Device, sample_rate: u64) -> Result<SupportedStreamConfig, String> {
    let mut configs: Vec<_> = device
        .supported_input_configs()
        .map_err(|error| error.to_string())?
        .filter_map(|config| config.try_with_sample_rate(sample_rate as u32))
        .collect();
    configs.sort_by_key(|config| config.sample_format() != SampleFormat::F32);
    match configs.into_iter().next() {
        Some(config) => Ok(config),
        None => device
            .default_input_config()
            .map_err(|error| error.to_string()),
    }
}

/// Opens an input stream pushing the captured audio, mixed down to mono, into `sample_buffer`.
fn capture<T>(
    device: &Device,
    config: StreamConfig,
    sample_buffer: &Arc<Mutex<Vec<f32>>>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let sample_buffer = sample_buffer.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            sample_buffer
                .lock()
                .unwrap()
                .extend(data.chunks_exact(channels).map(|frame| {
                    frame
                        .iter()
                        .map(|&sample| f32::from_sample(sample))
                        .sum::<f32>()
                        / channels as f32
                }))
        },
        |error| eprintln!("Audio input error: {error}"),
        None,
    )
}

impl OnlineSampleSource for StaticSystemSampleSource {
    fn samples(&mut self) -> Samples<'_> {
        self.samples.clear();
        std::mem::swap(&mut self.samples, &mut self.sample_buffer.lock().unwrap());

        self.amplification *=
            f64::powf(2.0, self.samples.len() as f64 / self.sample_rate * 2.0) as f32;
        self.amplification = f32::min(self.amplification, 256.0);

        if let Some(amplification) = self
            .samples
            .iter()
            .cloned()
            .map(f32::abs)
            .reduce(f32::max)
            .map(f32::recip)
        {
            self.amplification = self.amplification.min(amplification)
        }

        for sample in self.samples.iter_mut() {
            *sample *= self.amplification;
        }

        Samples {
            sample_rate: self.sample_rate,
            samples: &self.samples,
        }
    }

    fn unfocus(&mut self) {}

    fn focus(&mut self) {}

    fn ui(&mut self, _ui: &mut Ui) {}
}
