//! Contains implementation of the physics simulation

use std::time::Duration;

pub use self::{resampler::*, scene_2d::*, scene_3d::*};

mod resampler;
mod scene_2d;
mod scene_3d;

const SPHERE_MIN_RADIUS: f32 = 0.1;

/// The angular frequency in radians per second of the springs which pull the
/// spheres back to their origin. Lower values are softer.
const SPRING_FREQUENCY: f32 = 6.0;
/// The damping ratio of the springs. Below 1.0 the spheres swing past their
/// origin before they come to rest.
const SPRING_DAMPING_RATIO: f32 = 0.5;

/// How firmly overlapping spheres push each other apart, as natural frequency in
/// Hz. The default of Rapier is too soft for spheres which grow with the music.
const CONTACT_FREQUENCY: f32 = 120.0;
/// The damping ratio of the contacts. Higher values are softer.
const CONTACT_DAMPING_RATIO: f32 = 1.0;
/// The maximum speed at which overlapping spheres are pushed apart. Higher values
/// reduce the overlap on hard beats, but fling the spheres away.
const MAX_SEPARATION_SPEED: f32 = 10.0;

/// Stores the settings of the [`Simulation2D`] [`Simulation3D`] physics simulations
#[derive(Clone)]
pub struct SimulationSettings {
    /// The minimum radius for the spheres in the simulation.
    pub min_radius: f32,
}

impl Default for SimulationSettings {
    fn default() -> Self {
        Self {
            min_radius: SPHERE_MIN_RADIUS,
        }
    }
}

/// A [`Simulator`] is used to turn the level output from the audio analysis
/// into a scene using physics simulation.
pub trait Simulator {
    /// The Output Scene Type used.
    type Scene;

    /// Advances the simulation
    fn step(&mut self, delta_time: Duration, levels: &[f32]);

    /// Creates as snapshot of the current scene
    fn scene(&self) -> Self::Scene;
}
