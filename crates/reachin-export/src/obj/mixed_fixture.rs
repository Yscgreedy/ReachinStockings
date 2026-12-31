//! Shared by the legacy text regression and the Blender native import gate.
use bytemuck::Zeroable;
use reachin_geometry::{GarmentVertex, GeneratedMesh};

pub(crate) fn vertex(position: [f32; 3], uv: [f32; 2], normal: [f32; 3]) -> GarmentVertex {
    GarmentVertex { position, uv, normal, ..GarmentVertex::zeroed() }
}

pub fn mixed_mesh() -> GeneratedMesh {
    GeneratedMesh {
        name: "NonPlanarMixed".into(),
        vertices: vec![
            vertex([0.12345678, 0., 0.], [0., 0.12345678], [0., 0., 1.]),
            vertex([0.9, 0., 0.], [0.4, 0.12345678], [0., 0., 1.]),
            vertex([0.9, 0.9, 0.2], [0.4, 0.8], [0.1961161, 0., 0.9805807]),
            vertex([0.12345678, 0.9, 0.], [0., 0.8], [0., 0., 1.]),
            // Duplicate source position but a separate UV and index.
            vertex([0.12345678, 0., 0.], [1., 0.12345678], [0., 0., 1.]),
            vertex([1.8, 0., 0.], [1.25, 0.12345678], [0., 0., 1.]),
            vertex([1.8, 0.9, 0.25], [1.25, 0.8], [0.2425356, 0., 0.9701425]),
            vertex([0.12345678, 0.9, 0.], [1., 0.8], [0., 0., 1.]),
            vertex([0., 0.4, 0.3], [0.02, 0.5], [1., 0., 0.]),
        ],
        quads: vec![[0, 1, 2, 3], [4, 5, 6, 7]],
        // AC cyclic rotations, BD cyclic rotations, cap, duplicate AC.
        indices: vec![1, 2, 0, 2, 3, 0, 5, 7, 4, 6, 7, 5, 0, 3, 8, 0, 1, 2],
        squish_morph_deltas: vec![],
    }
}
