//! Leaf linear-blend skinning helpers shared across `reachin-geometry`
//! without depending on `dynamics` or any other sibling module.

use glam::{Mat4, Vec3};
use reachin_body::pose::SkinPalette;

#[inline]
pub(crate) fn skin_point(p: Vec3, joints: &[u16; 4], weights: &[f32; 4], mats: &[Mat4; 16]) -> Vec3 {
    let mut sum = 0.0_f32;
    let mut out = Vec3::ZERO;
    for k in 0..4 {
        let w = weights[k];
        if w > 0.0 {
            let j = (joints[k] as usize).min(15);
            out += mats[j].transform_point3(p) * w;
            sum += w;
        }
    }
    if sum > 1e-6 { out / sum } else { p }
}

pub(crate) fn palette_mat4s(pal: &SkinPalette) -> [Mat4; 16] {
    std::array::from_fn(|i| Mat4::from_cols_array_2d(&pal.matrices[i]))
}
