use crate::property::Property;
use crate::timecode::TimeCode;
use crate::vec2::Vec2;
#[allow(unused_imports)]
use crate::vec3::Vec3;
use serde::{Deserialize, Serialize};

/// Spatial transformation state for a layer, comprising anchor point, position, scale, and rotation.
/// Each component is modeled as an animatable `Property`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub anchor_point: Property<Vec2>,
    pub position: Property<Vec2>,
    pub scale: Property<Vec2>,
    pub rotation: Property<f32>,
    /// When true (the default), scale edits apply uniformly to X and Y as a
    /// single value, After Effects-style. When false, X and Y edit separately.
    #[serde(default = "default_scale_uniform")]
    pub scale_uniform: bool,
    /// Z depth of the position (3D readiness; the 2D evaluator ignores
    /// it until a 3D compositing pass consumes it).
    #[serde(
        default = "default_position_z",
        skip_serializing_if = "prop_f32_is_default"
    )]
    pub position_z: Property<f32>,
    /// Z depth of the anchor point (paired with position_z).
    #[serde(
        default = "default_anchor_z",
        skip_serializing_if = "prop_f32_is_default"
    )]
    pub anchor_z: Property<f32>,
    /// X-axis tilt in degrees (3D readiness; ignored by the 2D evaluator).
    #[serde(
        default = "default_rotation_x",
        skip_serializing_if = "prop_f32_is_default"
    )]
    pub rotation_x: Property<f32>,
    /// Y-axis tilt in degrees (3D readiness; ignored by the 2D evaluator).
    #[serde(
        default = "default_rotation_y",
        skip_serializing_if = "prop_f32_is_default"
    )]
    pub rotation_y: Property<f32>,
}

fn prop_f32_is_default(p: &Property<f32>) -> bool {
    p.is_default()
}

fn default_position_z() -> Property<f32> {
    Property::new("Position Z", 0.0)
}

fn default_anchor_z() -> Property<f32> {
    Property::new("Anchor Z", 0.0)
}

fn default_rotation_x() -> Property<f32> {
    Property::new("Rotation X", 0.0)
}

fn default_rotation_y() -> Property<f32> {
    Property::new("Rotation Y", 0.0)
}

const fn default_scale_uniform() -> bool {
    true
}

impl Transform {
    /// Create a transform with explicit initial values, maintaining standard motion graphics defaults
    /// (anchor: 0,0; pos: 0,0; scale: 100,100; rot: 0).
    pub fn new(anchor_point: Vec2, position: Vec2, scale: Vec2, rotation: f32) -> Self {
        Self {
            anchor_point: Property::with_default("Anchor Point", anchor_point, Vec2::ZERO),
            position: Property::with_default("Position", position, Vec2::ZERO),
            scale: Property::with_default("Scale", scale, Vec2::SCALE_100),
            rotation: Property::with_default("Rotation", rotation, 0.0),
            scale_uniform: true,
            position_z: default_position_z(),
            anchor_z: default_anchor_z(),
            rotation_x: default_rotation_x(),
            rotation_y: default_rotation_y(),
        }
    }

    /// Create a transform placed at the specified position with default anchor, scale, and rotation.
    pub fn from_position(position: Vec2) -> Self {
        Self {
            position: Property::with_default("Position", position, Vec2::ZERO),
            ..Default::default()
        }
    }

    /// Reset all transform properties to their default values.
    pub fn reset_all(&mut self) {
        self.anchor_point.reset();
        self.position.reset();
        self.scale.reset();
        self.rotation.reset();
        self.position_z.reset();
        self.anchor_z.reset();
        self.rotation_x.reset();
        self.rotation_y.reset();
    }

    /// Check if all transform properties are at their default values.
    pub fn is_default(&self) -> bool {
        self.anchor_point.is_default()
            && self.position.is_default()
            && self.scale.is_default()
            && self.rotation.is_default()
            && self.position_z.is_default()
            && self.anchor_z.is_default()
            && self.rotation_x.is_default()
            && self.rotation_y.is_default()
    }

    /// Check whether any of the transform properties are currently animated.
    pub fn is_animated(&self) -> bool {
        self.anchor_point.is_animated()
            || self.position.is_animated()
            || self.scale.is_animated()
            || self.rotation.is_animated()
            || self.position_z.is_animated()
            || self.anchor_z.is_animated()
            || self.rotation_x.is_animated()
            || self.rotation_y.is_animated()
    }

    /// Set uniform-scale mode. When turning uniform mode on with differing
    /// X/Y values, Y snaps to X so the single value is unambiguous.
    pub fn set_scale_uniform(&mut self, uniform: bool) {
        if uniform && !self.scale_uniform {
            let v = self.scale.value;
            self.scale.set_value(Vec2::new(v.x, v.x));
        }
        self.scale_uniform = uniform;
    }

    /// Evaluate all transform components at a given TimeCode.
    /// Returns `(anchor_point, position, scale, rotation)`.
    pub fn evaluate_at(&self, time: &TimeCode) -> (Vec2, Vec2, Vec2, f32) {
        (
            self.anchor_point.evaluate_at(time),
            self.position.evaluate_at(time),
            self.scale.evaluate_at(time),
            self.rotation.evaluate_at(time),
        )
    }

    /// 3D evaluation seam: anchor/position as Vec3 (z from the Z
    /// properties), scale as Vec2, rotation as (x, y, z) Euler degrees.
    /// The 2D evaluator ignores the Z/X/Y parts until 3D lands.
    pub fn evaluate_at_3d(
        &self,
        time: &TimeCode,
    ) -> (
        crate::vec3::Vec3,
        crate::vec3::Vec3,
        Vec2,
        crate::vec3::Vec3,
    ) {
        let a = self.anchor_point.evaluate_at(time);
        let p = self.position.evaluate_at(time);
        (
            crate::vec3::Vec3::new(a.x, a.y, self.anchor_z.evaluate_at(time)),
            crate::vec3::Vec3::new(p.x, p.y, self.position_z.evaluate_at(time)),
            self.scale.evaluate_at(time),
            crate::vec3::Vec3::new(
                self.rotation_x.evaluate_at(time),
                self.rotation_y.evaluate_at(time),
                self.rotation.evaluate_at(time),
            ),
        )
    }

    /// Evaluate all transform components at arbitrary floating-point seconds.
    /// Returns `(anchor_point, position, scale, rotation)`.
    pub fn evaluate_at_seconds(&self, seconds: f64) -> (Vec2, Vec2, Vec2, f32) {
        (
            self.anchor_point.evaluate_at_seconds(seconds),
            self.position.evaluate_at_seconds(seconds),
            self.scale.evaluate_at_seconds(seconds),
            self.rotation.evaluate_at_seconds(seconds),
        )
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            anchor_point: Property::new("Anchor Point", Vec2::ZERO),
            position: Property::new("Position", Vec2::ZERO),
            scale: Property::new("Scale", Vec2::SCALE_100),
            rotation: Property::new("Rotation", 0.0),
            scale_uniform: true,
            position_z: default_position_z(),
            anchor_z: default_anchor_z(),
            rotation_x: default_rotation_x(),
            rotation_y: default_rotation_y(),
        }
    }
}
