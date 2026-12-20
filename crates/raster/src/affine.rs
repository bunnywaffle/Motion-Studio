/// Like `fold_transform`, applied after a projective map.
pub fn fold_transform_proj(
    map: Proj,
    cx: f32,
    cy: f32,
    tx: f32,
    ty: f32,
    scale_pct: f32,
    rot_deg: f32,
) -> Proj {
    let id = Aff {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };
    Proj::from_aff(fold_transform(id, cx, cy, tx, ty, scale_pct, rot_deg)).mul(map)
}

// Affine helpers (local <-> composition px)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Aff {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

pub fn aff_invert(m: Aff) -> Option<Aff> {
    let det = m.a * m.d - m.b * m.c;
    if !det.is_finite() || det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    Some(Aff {
        a: m.d * inv,
        b: -m.b * inv,
        c: -m.c * inv,
        d: m.a * inv,
        tx: (m.c * m.ty - m.d * m.tx) * inv,
        ty: (m.b * m.tx - m.a * m.ty) * inv,
    })
}

pub fn aff_apply(m: Aff, x: f32, y: f32) -> (f32, f32) {
    (m.a * x + m.c * y + m.tx, m.b * x + m.d * y + m.ty)
}

/// Compose two affines: apply `inner` first, then `outer`.
pub fn aff_mul(outer: Aff, inner: Aff) -> Aff {
    Aff {
        a: outer.a * inner.a + outer.c * inner.b,
        b: outer.b * inner.a + outer.d * inner.b,
        c: outer.a * inner.c + outer.c * inner.d,
        d: outer.b * inner.c + outer.d * inner.d,
        tx: outer.a * inner.tx + outer.c * inner.ty + outer.tx,
        ty: outer.b * inner.tx + outer.d * inner.ty + outer.ty,
    }
}

/// 3x3 projective map (homography), row-major:
/// `[m0 m1 m2; m3 m4 m5; m6 m7 m8]`,
/// `(x, y) -> ((m0x+m1y+m2)/w, (m3x+m4y+m5)/w)`, `w = m6x+m7y+m8`.
#[derive(Clone, Copy, Debug)]
pub struct Proj {
    pub m: [[f32; 3]; 3],
}

impl Proj {
    pub const IDENTITY: Self = Self {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub fn from_aff(a: Aff) -> Self {
        Self {
            m: [[a.a, a.c, a.tx], [a.b, a.d, a.ty], [0.0, 0.0, 1.0]],
        }
    }

    /// Row-major homography; None when non-finite.
    pub fn from_homography(h: [[f32; 3]; 3]) -> Option<Self> {
        if h.iter().flatten().all(|v| v.is_finite()) {
            Some(Self { m: h })
        } else {
            None
        }
    }

    pub fn translation(tx: f32, ty: f32) -> Self {
        Self {
            m: [[1.0, 0.0, tx], [0.0, 1.0, ty], [0.0, 0.0, 1.0]],
        }
    }

    pub fn scale(sx: f32, sy: f32) -> Self {
        Self {
            m: [[sx, 0.0, 0.0], [0.0, sy, 0.0], [0.0, 0.0, 1.0]],
        }
    }

    /// Compose: apply `inner` first, then `outer`.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, inner: Self) -> Self {
        let (a, b) = (self.m, inner.m);
        let mut out = [[0.0f32; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
            }
        }
        Self { m: out }
    }

    pub fn inverse(&self) -> Option<Self> {
        let m = self.m;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        Some(Self {
            m: [
                [
                    (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv,
                    (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv,
                    (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv,
                ],
                [
                    (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv,
                    (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv,
                    (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv,
                ],
                [
                    (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv,
                    (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv,
                    (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv,
                ],
            ],
        })
    }

    pub fn apply(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let m = self.m;
        let w = m[2][0] * x + m[2][1] * y + m[2][2];
        if w.abs() < 1e-9 {
            return None;
        }
        Some((
            (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
            (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
        ))
    }
}

/// Skew about a pivot (degrees), for the Perspective effect.
pub fn skew_about(sx_deg: f32, sy_deg: f32, cx: f32, cy: f32) -> Aff {
    let (tx, ty) = (sx_deg.to_radians().tan(), sy_deg.to_radians().tan());
    // T(c) * Sk * T(-c).
    let (sx, sy) = (tx.clamp(-2.0, 2.0), ty.clamp(-2.0, 2.0));
    Aff {
        a: 1.0,
        b: sy,
        c: sx,
        d: 1.0,
        tx: -sx * cy,
        ty: -sy * cx,
    }
}

/// Post-transform for the Transform stock plug-in: translate (`tx`, `ty`
/// in output px), uniform scale (percent), and rotation (degrees) about
/// (`cx`, `cy`), applied AFTER an existing local->output map.
pub fn fold_transform(
    map: Aff,
    cx: f32,
    cy: f32,
    tx: f32,
    ty: f32,
    scale_pct: f32,
    rot_deg: f32,
) -> Aff {
    let s = (scale_pct / 100.0).max(0.01);
    let r = rot_deg.to_radians();
    let (c, sn) = (r.cos(), r.sin());
    // T(cx+tx, cy+ty) * R * S * T(-cx, -cy), then the existing map.
    let post = Aff {
        a: s * c,
        b: s * sn,
        c: -s * sn,
        d: s * c,
        tx: cx + tx - s * c * cx + s * sn * cy,
        ty: cy + ty - s * sn * cx - s * c * cy,
    };
    aff_mul(post, map)
}

// ---------------------------------------------------------------------------
