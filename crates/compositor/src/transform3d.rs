//! 3D affine transforms for the future 3D compositing pass.
//!
//! Column-vector convention: `p' = M * p`, stored column-major in
//! 4 columns of vec4 (m[col][row]). The 2D evaluator is untouched;
//! this module is the math seam a 3D evaluator will consume. A layer
//! at z=0 with no X/Y tilt must reduce exactly to its
//! AffineTransform2D (see from_layer_transform).

use crate::transform::{AffineTransform2D, EvaluatedTransform};
use project::{Camera3d, TimeCode, Transform, Vec3};

/// Rigid-affine 4x4 transform (column-major columns).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AffineTransform3D {
    pub columns: [[f32; 4]; 4],
}

impl AffineTransform3D {
    pub const IDENTITY: Self = Self {
        columns: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// Build from four columns (column-major).
    pub fn from_columns(columns: [[f32; 4]; 4]) -> Self {
        Self { columns }
    }

    pub fn from_translation(t: Vec3) -> Self {
        let mut m = Self::IDENTITY;
        m.columns[3] = [t.x, t.y, t.z, 1.0];
        m
    }

    pub fn from_scale(s: Vec3) -> Self {
        Self {
            columns: [
                [s.x, 0.0, 0.0, 0.0],
                [0.0, s.y, 0.0, 0.0],
                [0.0, 0.0, s.z, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_rotation_x_degrees(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            columns: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, c, s, 0.0],
                [0.0, -s, c, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_rotation_y_degrees(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            columns: [
                [c, 0.0, -s, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [s, 0.0, c, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_rotation_z_degrees(deg: f32) -> Self {
        // Matches AffineTransform2D's clockwise-in-screen-space Z rotation.
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            columns: [
                [c, s, 0.0, 0.0],
                [-s, c, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// Euler XYZ intrinsic composition: Rz * Ry * Rx.
    pub fn from_euler_degrees(euler: Vec3) -> Self {
        Self::from_rotation_z_degrees(euler.z)
            * Self::from_rotation_y_degrees(euler.y)
            * Self::from_rotation_x_degrees(euler.x)
    }

    /// Layer transform at a timecode: T(position) * R(euler) * S(scale)
    /// times T(-anchor), with Z components included (today's 2D evaluator
    /// uses only the XY/Z-rotation part of this).
    pub fn from_layer_transform(transform: &Transform, time: &TimeCode) -> Self {
        let (anchor, position, scale, euler) = transform.evaluate_at_3d(time);
        Self::from_translation(position)
            * Self::from_euler_degrees(euler)
            * Self::from_scale(Vec3::new(scale.x / 100.0, scale.y / 100.0, 1.0))
            * Self::from_translation(-anchor)
    }

    /// Build from an evaluated transform (including its 3D channels).
    pub fn from_evaluated(t: &EvaluatedTransform) -> Self {
        Self::from_translation(Vec3::new(t.position.x, t.position.y, t.position_z))
            * Self::from_euler_degrees(Vec3::new(t.rotation_x, t.rotation_y, t.rotation))
            * Self::from_scale(Vec3::new(t.scale.x / 100.0, t.scale.y / 100.0, 1.0))
            * Self::from_translation(Vec3::new(-t.anchor_point.x, -t.anchor_point.y, -t.anchor_z))
    }

    /// Layer transform with its parent chain's 2D world map folded in.
    pub fn layer_world_3d(t: &EvaluatedTransform) -> Self {
        let parent = t
            .local_matrix
            .inverse()
            .map(|inv| t.world_matrix * inv)
            .unwrap_or(AffineTransform2D::IDENTITY);
        let p = &parent;
        let parent4 = Self::from_columns([
            [p.a, p.b, 0.0, 0.0],
            [p.c, p.d, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [p.tx, p.ty, 0.0, 1.0],
        ]);
        parent4 * Self::from_evaluated(t)
    }

    /// Row-major 3x3 homography mapping this transform's local z=0 plane
    /// to composition pixels (origin at comp center) through `camera`.
    /// None when the result is non-finite.
    pub fn plane_homography(&self, camera: &Camera3d) -> Option<[[f32; 3]; 3]> {
        let r0 = camera.rotate(Vec3::new(1.0, 0.0, 0.0));
        let r1 = camera.rotate(Vec3::new(0.0, 1.0, 0.0));
        let r2 = camera.rotate(Vec3::new(0.0, 0.0, 1.0));
        let pos = camera.position;
        let f = camera.focal_length;
        let dot = |a: Vec3, b: Vec3| a.x * b.x + a.y * b.y + a.z * b.z;
        let p = [
            [f * r0.x, f * r0.y, f * r0.z, -f * dot(r0, pos)],
            [f * r1.x, f * r1.y, f * r1.z, -f * dot(r1, pos)],
            [r2.x, r2.y, r2.z, -dot(r2, pos)],
        ];
        let m = &self.columns;
        let col = |c: usize| [m[c][0], m[c][1], m[c][2], m[c][3]];
        let (c0, c1, c3) = (col(0), col(1), col(3));
        let row =
            |r: &[f32; 4], c: &[f32; 4]| r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + r[3] * c[3];
        let h = [
            [row(&p[0], &c0), row(&p[0], &c1), row(&p[0], &c3)],
            [row(&p[1], &c0), row(&p[1], &c1), row(&p[1], &c3)],
            [row(&p[2], &c0), row(&p[2], &c1), row(&p[2], &c3)],
        ];
        if h.iter().flatten().all(|v| v.is_finite()) {
            Some(h)
        } else {
            None
        }
    }

    /// Apply to a point (affine: w is carried through; use
    /// transform_point_projective when w may differ from 1).
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let m = &self.columns;
        Vec3::new(
            m[0][0] * p.x + m[1][0] * p.y + m[2][0] * p.z + m[3][0],
            m[0][1] * p.x + m[1][1] * p.y + m[2][1] * p.z + m[3][1],
            m[0][2] * p.x + m[1][2] * p.y + m[2][2] * p.z + m[3][2],
        )
    }

    /// Apply with perspective divide (for matrices with a w row).
    pub fn transform_point_projective(&self, p: Vec3) -> Option<Vec3> {
        let m = &self.columns;
        let w = m[0][3] * p.x + m[1][3] * p.y + m[2][3] * p.z + m[3][3];
        if w.abs() < 1e-9 {
            return None;
        }
        let v = self.transform_point(p);
        Some(v / w)
    }

    /// The XY block as a 2D affine (z ignored). For a z=0 layer with no
    /// X/Y tilt this equals the layer's AffineTransform2D.
    pub fn to_affine_2d(&self) -> AffineTransform2D {
        let m = &self.columns;
        AffineTransform2D {
            a: m[0][0],
            b: m[0][1],
            c: m[1][0],
            d: m[1][1],
            tx: m[3][0],
            ty: m[3][1],
        }
    }

    /// General 4x4 inverse (adjugate); None when singular.
    #[allow(clippy::needless_range_loop)] // index math is the algorithm
    pub fn inverse(&self) -> Option<Self> {
        let m = &self.columns;
        // Rows for readability: r[row][col] = m[col][row].
        let r = |row: usize, col: usize| m[col][row];
        let det3 = |a: [[f32; 3]; 3]| -> f32 {
            a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
                - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
                + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
        };
        let sub = |skip_r: usize, skip_c: usize| -> [[f32; 3]; 3] {
            let mut out = [[0.0f32; 3]; 3];
            let mut oi = 0;
            for i in 0..4 {
                if i == skip_r {
                    continue;
                }
                let mut oj = 0;
                for j in 0..4 {
                    if j == skip_c {
                        continue;
                    }
                    out[oi][oj] = r(i, j);
                    oj += 1;
                }
                oi += 1;
            }
            out
        };
        let mut det = 0.0f32;
        for c in 0..4 {
            let sign = if c % 2 == 0 { 1.0 } else { -1.0 };
            det += sign * r(0, c) * det3(sub(0, c));
        }
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let mut inv = [[0.0f32; 4]; 4];
        for row in 0..4 {
            for col in 0..4 {
                let sign = if (row + col) % 2 == 0 { 1.0 } else { -1.0 };
                inv[col][row] = sign * det3(sub(col, row)) / det;
            }
        }
        Some(Self { columns: inv })
    }
}

impl Default for AffineTransform3D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl std::ops::Mul for AffineTransform3D {
    type Output = Self;
    /// self * rhs: apply rhs first, then self.
    #[allow(clippy::needless_range_loop)] // index math is the algorithm
    fn mul(self, rhs: Self) -> Self {
        let mut out = [[0.0f32; 4]; 4];
        for col in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0f32;
                for k in 0..4 {
                    sum += self.columns[k][row] * rhs.columns[col][k];
                }
                out[col][row] = sum;
            }
        }
        Self { columns: out }
    }
}

impl std::ops::MulAssign for AffineTransform3D {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl std::ops::Mul<Vec3> for AffineTransform3D {
    type Output = Vec3;
    fn mul(self, p: Vec3) -> Self::Output {
        self.transform_point(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::Vec2;

    #[test]
    fn compose_and_inverse_round_trip() {
        let m = AffineTransform3D::from_translation(Vec3::new(10.0, -4.0, 7.0))
            * AffineTransform3D::from_euler_degrees(Vec3::new(15.0, -30.0, 45.0))
            * AffineTransform3D::from_scale(Vec3::new(2.0, 0.5, 3.0));
        let p = Vec3::new(1.0, 2.0, 3.0);
        let q = m.transform_point(p);
        let inv = m.inverse().expect("invertible");
        let back = inv.transform_point(q);
        assert!(
            (back.x - p.x).abs() < 1e-4
                && (back.y - p.y).abs() < 1e-4
                && (back.z - p.z).abs() < 1e-4
        );
        assert_eq!(m * AffineTransform3D::IDENTITY, m);
    }

    #[test]
    fn layer_transform_reduces_to_2d_when_flat() {
        let mut t = Transform::default();
        t.position.set_value(Vec2::new(120.0, -40.0));
        t.anchor_point.set_value(Vec2::new(10.0, 20.0));
        t.scale.set_value(Vec2::new(150.0, 50.0));
        t.rotation.set_value(30.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let m3 = AffineTransform3D::from_layer_transform(&t, &tc);
        let m2 = AffineTransform2D::from_transform(&t);
        let p = Vec3::new(33.0, -7.0, 0.0);
        let q3 = m3.transform_point(p);
        let q2 = m2.transform_point(Vec2::new(p.x, p.y));
        assert!(
            (q3.x - q2.x).abs() < 1e-3 && (q3.y - q2.y).abs() < 1e-3,
            "{q3:?} vs {q2:?}"
        );
        assert!(q3.z.abs() < 1e-6);
    }

    fn apply_h(h: &[[f32; 3]; 3], x: f32, y: f32) -> (f32, f32) {
        let w = h[2][0] * x + h[2][1] * y + h[2][2];
        (
            (h[0][0] * x + h[0][1] * y + h[0][2]) / w,
            (h[1][0] * x + h[1][1] * y + h[1][2]) / w,
        )
    }

    #[test]
    fn plane_homography_projects_depth_and_tilt() {
        let cam = Camera3d::default();
        let tc = TimeCode::from_frames(0, 30.0);
        let mut t = Transform::default();
        t.position.set_value(Vec2::new(10.0, 20.0));
        t.anchor_point.set_value(Vec2::ZERO);

        // Flat z=0 with the default camera is identity (+ translation).
        let ev = EvaluatedTransform::from_node_transform_at(&t, &tc);
        assert!(!ev.is_3d());
        let h = AffineTransform3D::layer_world_3d(&ev)
            .plane_homography(&cam)
            .unwrap();
        let (x, y) = apply_h(&h, 5.0, -3.0);
        assert!(
            (x - 15.0).abs() < 1e-3 && (y - 17.0).abs() < 1e-3,
            "{x},{y}"
        );

        // Pushed toward the camera: z = -600 doubles the apparent size.
        t.position_z.set_value(-600.0);
        let ev = EvaluatedTransform::from_node_transform_at(&t, &tc);
        assert!(ev.is_3d());
        let h = AffineTransform3D::layer_world_3d(&ev)
            .plane_homography(&cam)
            .unwrap();
        let (x0, y0) = apply_h(&h, 0.0, 0.0);
        assert!(
            (x0 - 20.0).abs() < 1e-2 && (y0 - 40.0).abs() < 1e-2,
            "{x0},{y0}"
        );
        let (x1, _) = apply_h(&h, 10.0, 0.0);
        assert!((x1 - x0 - 20.0).abs() < 1e-2, "closer layer must scale 2x");

        // Tilted plane: the perspective row varies across local X.
        t.position_z.set_value(0.0);
        t.rotation_y.set_value(45.0);
        let ev = EvaluatedTransform::from_node_transform_at(&t, &tc);
        let h = AffineTransform3D::layer_world_3d(&ev)
            .plane_homography(&cam)
            .unwrap();
        assert!(h[2][0].abs() > 1e-4, "tilt must introduce perspective");
        let (_, _) = apply_h(&h, 100.0, 0.0);
    }
}
