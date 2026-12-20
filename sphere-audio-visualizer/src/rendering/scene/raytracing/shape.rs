//! Contains the shapes supported by the raytracer

use glam::{vec3a, Mat4, Vec3A};

/// A shape of the raytracer scene
pub trait Shape: Send + Sync {
    /// Returns the bounding box of the shape
    fn bounding_box(&self) -> AABB;
}

/// An Axis Aligned Bounding Box, laid out like `AABB` in raytracing.wesl
#[repr(C, align(16))]
#[derive(Clone)]
pub struct AABB {
    min: Vec3A,
    max: Vec3A,
}

impl AABB {
    /// Creates an empty bounding box
    pub fn empty() -> AABB {
        Self {
            min: Vec3A::splat(f32::INFINITY),
            max: Vec3A::splat(f32::NEG_INFINITY),
        }
    }

    /// expands the bounding box to contain this point
    pub fn add_point(&mut self, point: Vec3A) -> &mut Self {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
        self
    }

    /// expands the bounding box to contain this point
    pub fn with_point(mut self, point: Vec3A) -> Self {
        self.add_point(point);
        self
    }

    /// expands the bounding box to contain another bounding box
    pub fn add_aabb(&mut self, aabb: &AABB) -> &mut Self {
        self.min = self.min.min(aabb.min);
        self.max = self.max.max(aabb.max);
        self
    }
}

/// Implements a sphere shape with glossy material, laid out like `Sphere` in raytracing.wesl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
pub struct Sphere {
    position: Vec3A,
    color: Vec3A,
    radius: f32,
    n: f32,
}

impl Sphere {
    /// Creates a new Sphere shape
    /// - `position` Represents the position of the sphere in world space
    /// - `color` Represents the color of the sphere
    /// - `radius` Represents the radius of the sphere
    /// - `n` refractive factor of the sphere material
    pub fn new(position: Vec3A, color: Vec3A, radius: f32, n: f32) -> Self {
        Self {
            position,
            color,
            radius,
            n,
        }
    }
}

impl Shape for Sphere {
    fn bounding_box(&self) -> AABB {
        AABB {
            min: self.position - self.radius,
            max: self.position + self.radius,
        }
    }
}

/// Implements a rectangle shape with a normal pointing into positive y-axis
/// direction, a side length of 1.0 and emissive material, laid out like `Rect`
/// in raytracing.wesl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
pub struct Rect {
    transform: Mat4,
    color: Vec3A,
}

impl Rect {
    /// Creates a new instance:
    /// - `transform` Represents the world to rectangle space transform
    /// - `color` Represents the color of the rectangle
    pub fn new(transform: Mat4, color: Vec3A) -> Self {
        Self { transform, color }
    }
}

impl Shape for Rect {
    fn bounding_box(&self) -> AABB {
        let transform = self.transform.inverse();

        AABB::empty()
            .with_point(transform.transform_point3a(vec3a(0.5, 0.0, 0.5)))
            .with_point(transform.transform_point3a(vec3a(-0.5, 0.0, 0.5)))
            .with_point(transform.transform_point3a(vec3a(0.5, 0.0, -0.5)))
            .with_point(transform.transform_point3a(vec3a(-0.5, 0.0, -0.5)))
    }
}
