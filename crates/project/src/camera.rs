use crate::vec2::Vec2;
use crate::vec3::Vec3;
use serde::{Deserialize, Serialize};

/// Composition camera for future 3D compositing (data-only today: the
/// 2D renderer ignores it).
///
/// Convention: the camera sits at `position` rotated by `rotation_deg`
/// (Euler XYZ, degrees) and looks along its local +Z axis. A focal
/// length in pixels gives the perspective scale `focal / view_z` for
/// points in front of the camera. With the default camera at
/// (0, 0, -focal) and no rotation, the z=0 plane projects 1:1, matching
/// the current 2D canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera3d {
    /// Camera position in composition (comp-px) space.
    #[serde(default)]
    pub position: Vec3,
    /// Euler rotation in degrees (x = pitch, y = yaw, z = roll).
    #[serde(default)]
    pub rotation_deg: Vec3,
    /// Focal length in pixels (perspective scale numerator).
    #[serde(default = "default_focal_length")]
    pub focal_length: f32,
}

const fn default_focal_length() -> f32 {
    1200.0
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, -default_focal_length()),
            rotation_deg: Vec3::ZERO,
            focal_length: default_focal_length(),
        }
    }
}

impl Camera3d {
    /// True when the camera is at its default (identity 2D-equivalent) pose.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Rotate a vector by the camera Euler angles (Z*Y*X order, degrees).
    pub fn rotate(&self, v: Vec3) -> Vec3 {
        rotate_z(v, self.rotation_deg.z.to_radians())
            .pipe(|v| rotate_y(v, self.rotation_deg.y.to_radians()))
            .pipe(|v| rotate_x(v, self.rotation_deg.x.to_radians()))
    }

    /// Inverse-rotated view vector for a world point (camera space:
    /// x right, y down-screen in comp space, z forward).
    pub fn view_space(&self, world: Vec3) -> Vec3 {
        let rel = world - self.position;
        // Inverse of rotate(): undo X, then Y, then Z.
        let v = rotate_x(rel, -self.rotation_deg.x.to_radians());
        let v = rotate_y(v, -self.rotation_deg.y.to_radians());
        rotate_z(v, -self.rotation_deg.z.to_radians())
    }

    /// Perspective-project a world point to composition pixels.
    /// Returns None when the point is on or behind the camera plane.
    pub fn project_point(&self, world: Vec3) -> Option<Vec2> {
        let v = self.view_space(world);
        if v.z <= 1e-6 {
            return None;
        }
        let s = self.focal_length / v.z;
        Some(Vec2::new(v.x * s, v.y * s))
    }
}

fn rotate_x(v: Vec3, rad: f32) -> Vec3 {
    let (s, c) = rad.sin_cos();
    Vec3::new(v.x, v.y * c - v.z * s, v.y * s + v.z * c)
}

fn rotate_y(v: Vec3, rad: f32) -> Vec3 {
    let (s, c) = rad.sin_cos();
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

fn rotate_z(v: Vec3, rad: f32) -> Vec3 {
    let (s, c) = rad.sin_cos();
    Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z)
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_camera_projects_plane_one_to_one() {
        let cam = Camera3d::default();
        let p = cam
            .project_point(Vec3::new(10.0, 20.0, 0.0))
            .expect("in front");
        assert!((p.x - 10.0).abs() < 1e-4 && (p.y - 20.0).abs() < 1e-4);
    }

    #[test]
    fn closer_points_project_larger() {
        let cam = Camera3d::default();
        let near = cam
            .project_point(Vec3::new(10.0, 0.0, -600.0))
            .expect("in front");
        // z=600 is halfway to the camera plane distance 1200 -> scale 2.
        assert!((near.x - 20.0).abs() < 1e-3);
        assert!(cam.project_point(Vec3::new(0.0, 0.0, -5000.0)).is_none());
    }
}
