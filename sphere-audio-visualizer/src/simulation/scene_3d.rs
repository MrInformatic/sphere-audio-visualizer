//! Contains implementation of the 3D physics simulation

use std::time::Duration;

use rand::{rngs::StdRng, RngExt, SeedableRng};
use rapier3d::{
    math::Vec3,
    prelude::{
        ColliderBuilder, ColliderHandle, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle,
        SpringCoefficients,
    },
};

use crate::module::Module;

use super::{
    SimulationSettings, Simulator, CONTACT_DAMPING_RATIO, CONTACT_FREQUENCY, MAX_SEPARATION_SPEED,
    SPHERE_MIN_RADIUS, SPRING_DAMPING_RATIO, SPRING_FREQUENCY,
};

/// Stores data from a 3D sphere
pub struct Sphere3D {
    /// The radius of the sphere
    pub radius: f32,
    /// The position of the sphere
    pub position: Vec3,
}

struct SphereData3D {
    origin: Vec3,
    rigid_body: RigidBodyHandle,
    collider: ColliderHandle,
}

/// Implements the 3D Physics simulation
pub struct Simulation3D {
    world: PhysicsWorld,
    spheres: Vec<SphereData3D>,
    min_radius: f32,
    /// Seeded so that the same audio always produces the same frames.
    rng: StdRng,
}

impl Simulation3D {
    /// Creates a new instance
    pub fn new(min_radius: f32) -> Self {
        let mut world = PhysicsWorld {
            gravity: Default::default(),
            ..Default::default()
        };
        world.integration_parameters.contact_softness =
            SpringCoefficients::new(CONTACT_FREQUENCY, CONTACT_DAMPING_RATIO);
        world
            .integration_parameters
            .normalized_max_corrective_velocity = MAX_SEPARATION_SPEED;

        let spheres = vec![];

        Self {
            world,
            spheres,
            min_radius,
            rng: StdRng::seed_from_u64(0),
        }
    }

    /// Gets the min radius of the spheres
    pub fn min_radius(&self) -> f32 {
        self.min_radius
    }

    /// Sets the min radius of the spheres
    pub fn set_min_radius(&mut self, min_radius: f32) -> &mut Self {
        self.min_radius = min_radius;
        self
    }

    /// Sets the min radius of the spheres
    pub fn with_min_radius(mut self, min_radius: f32) -> Self {
        self.set_min_radius(min_radius);
        self
    }
}

impl Simulator for Simulation3D {
    type Scene = Vec<Sphere3D>;

    fn step(&mut self, delta_time: Duration, levels: &[f32]) {
        let delta_time_seconds = delta_time.as_secs_f32();

        let levels = levels.iter();
        let sphere_count = levels.len();

        let offset = (sphere_count - 1) as f32 * 0.5;
        let factor = 16.0 / sphere_count as f32;

        if sphere_count < self.spheres.len() {
            unsafe { self.spheres.set_len(sphere_count) }
        }

        for (i, level) in levels.enumerate() {
            let radius = self.min_radius.max(*level);

            match self.spheres.get_mut(i) {
                Some(sphere) => {
                    sphere.origin.x = (i as f32 - offset) * factor;

                    if let Some(collider) = self.world.colliders.get_mut(sphere.collider) {
                        if let Some(sphere) = collider.shape_mut().as_ball_mut() {
                            sphere.radius = radius;
                        }
                    }

                    if let Some(rigid_body) = self.world.bodies.get_mut(sphere.rigid_body) {
                        let displacement = rigid_body.translation() - sphere.origin;
                        let acceleration = -displacement * SPRING_FREQUENCY * SPRING_FREQUENCY;

                        rigid_body.set_linvel(
                            rigid_body.linvel() + acceleration * delta_time_seconds,
                            true,
                        );
                    }
                }
                None => {
                    let origin = Vec3::new(
                        (i as f32 - offset) * factor,
                        self.rng.random_range(-0.05..0.05),
                        self.rng.random_range(-0.05..0.05),
                    );

                    let rigid_body = RigidBodyBuilder::dynamic()
                        .translation(origin)
                        .linear_damping(2.0 * SPRING_DAMPING_RATIO * SPRING_FREQUENCY)
                        .build();

                    let collider = ColliderBuilder::ball(radius)
                        .friction(0.0)
                        .density(1.0)
                        .build();

                    let (rigid_body, collider) = self.world.insert(rigid_body, collider);

                    self.spheres.push(SphereData3D {
                        origin,
                        rigid_body,
                        collider,
                    });
                }
            }
        }

        self.world.integration_parameters.dt = delta_time_seconds;
        self.world.step();
    }

    fn scene(&self) -> Self::Scene {
        self.spheres
            .iter()
            .filter_map(|sphere| {
                let rigid_body = self.world.bodies.get(sphere.rigid_body)?;
                let collider = self.world.colliders.get(sphere.collider)?;

                let sphere = collider.shape().as_ball()?;

                Some(Sphere3D {
                    radius: sphere.radius,
                    position: rigid_body.translation(),
                })
            })
            .collect()
    }
}

impl Default for Simulation3D {
    fn default() -> Self {
        Self::new(SPHERE_MIN_RADIUS)
    }
}

impl Module for Simulation3D {
    type Settings = SimulationSettings;

    fn set_settings(&mut self, settings: Self::Settings) -> &mut Self {
        self.set_min_radius(settings.min_radius)
    }

    fn settings(&self) -> Self::Settings {
        SimulationSettings {
            min_radius: self.min_radius(),
        }
    }
}
