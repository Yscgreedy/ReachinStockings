//! Opt-in material tracking on the original and exactly retained raw faces.
//! Authored references are local to one generated topology, before tangent splits.
mod certified;
pub use certified::{InverseError, PatchHit, PatchQueryError, locate_patch};

use crate::{
    AssetProvenance, FaceRetention, GarmentVertex, GeneratedMesh, StockingAssetSet,
    skin_palette::{palette_mat4s, skin_point},
    mesher::bind_leg,
};
use glam::Vec3;
use reachin_body::{pose::SkinPalette, skeleton::bones};
use reachin_core::{
    leg_override::LegSide,
    stitch_chart::{
        ChartError, MappedSample, StitchChart, TriangleReference, UParity,
        patch::{Address, Owner, PatchChart},
        surface_barycentric,
    },
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Level {
    Lod0,
    Lod1,
    Lod2,
}

pub enum Reference<'a> {
    Leg(&'a StitchChart, &'a TriangleReference),
    Patch(&'a PatchChart, &'a [Address; 3]),
}

/// A producer supplies the original ordered vertex IDs, not a render UV match.
pub struct Binding<'a> {
    pub source_triangle: u32,
    pub vertices: [u32; 3],
    pub reference: Reference<'a>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MaterialPoint {
    Leg(MappedSample),
    Patch(Address),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    MissingReference,
    MissingLod,
    Collapsed,
    Replaced,
    InvalidProvenance,
    WrongOwner,
    InvalidSkin,
    Chart(ChartError),
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Mapped {
        source_triangle: u32,
        level: Level,
        output_triangle: u32,
        position: [f64; 3],
        material: MaterialPoint,
    },
    LegacyUvOnly {
        reason: Failure,
        legacy_uv: [f64; 2],
    },
    Unmapped {
        reason: Failure,
    },
}

pub struct PosedFace<'a> {
    binding: &'a Binding<'a>,
    level: Level,
    output_triangle: u32,
    positions: [[f64; 3]; 3],
}

fn face(mesh: &GeneratedMesh, index: u32) -> Result<[u32; 3], Failure> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .get(index as usize)
        .copied()
        .ok_or(Failure::InvalidProvenance)
}

fn check_skin(v: &GarmentVertex) -> Result<(), Failure> {
    if v.weights.iter().any(|&w| !w.is_finite() || w < 0.)
        || (v.weights.iter().sum::<f32>() - 1.).abs() > 1e-4
        || v.joints
            .iter()
            .zip(v.weights)
            .any(|(&j, w)| w > 0. && usize::from(j) > bones::BALL_R)
    {
        return Err(Failure::InvalidSkin);
    }
    Ok(())
}

fn ownership(
    binding: &Binding<'_>,
    vertices: [&GarmentVertex; 3],
    toe: bool,
) -> Result<(), Failure> {
    let owner = match &binding.reference {
        Reference::Leg(chart, _) if !toe => chart.identity().side,
        Reference::Patch(chart, _) => match chart.identity().owner {
            Owner::Toe(side) if toe => side,
            Owner::SharedCrotch if !toe => {
                // Explicit authoring is required. Mixed pelvis/thigh support
                // is a guard against relabelling unilateral faces, not a locator.
                let supports = |bone| {
                    vertices.iter().any(|v| {
                        v.joints
                            .iter()
                            .zip(v.weights)
                            .any(|(&j, w)| usize::from(j) == bone && w > 0.)
                    })
                };
                return if supports(bones::PELVIS)
                    && supports(bones::THIGH_L)
                    && supports(bones::THIGH_R)
                {
                    Ok(())
                } else {
                    Err(Failure::WrongOwner)
                };
            }
            _ => return Err(Failure::WrongOwner),
        },
        _ => return Err(Failure::WrongOwner),
    };
    let expected = match owner {
        LegSide::Left => reachin_body::LegSide::Left,
        LegSide::Right => reachin_body::LegSide::Right,
    };
    if vertices.iter().any(|v| bind_leg(v) != Some(expected)) {
        return Err(Failure::WrongOwner);
    }
    Ok(())
}

impl<'a> PosedFace<'a> {
    /// Use assets and provenance from the same generation and its own skeleton.
    pub fn bind(
        assets: &StockingAssetSet,
        provenance: &AssetProvenance,
        binding: &'a Binding<'a>,
        level: Level,
        palette: &SkinPalette,
    ) -> Result<Self, Failure> {
        let invalid = Failure::InvalidProvenance;
        let index = binding.source_triangle as usize;
        let source = face(&assets.lod0, binding.source_triangle)?;
        if source != binding.vertices
            || provenance.lod0_toe_cap_faces.len() != assets.lod0.tri_count()
        {
            return Err(invalid);
        }
        let [a, b, c] = source.map(|j| assets.lod0.vertices.get(j as usize).ok_or(invalid));
        let original = [a?, b?, c?];
        for v in original {
            check_skin(v)?
        }
        ownership(binding, original, provenance.lod0_toe_cap_faces[index])?;
        let (mesh, map) = match level {
            Level::Lod0 => (&assets.lod0, None),
            Level::Lod1 => (
                &assets.lod1,
                Some(provenance.lod1.as_ref().ok_or(Failure::MissingLod)?),
            ),
            Level::Lod2 => (
                &assets.lod2,
                Some(provenance.lod2.as_ref().ok_or(Failure::MissingLod)?),
            ),
        };
        let output_triangle = if let Some(map) = map {
            let target = match *map.face_retentions.get(index).ok_or(invalid)? {
                FaceRetention::Retained { output_triangle } => output_triangle,
                FaceRetention::LostCollapsed => return Err(Failure::Collapsed),
                FaceRetention::LostReplaced => return Err(Failure::Replaced),
            };
            if map.output_face_origin.get(target as usize) != Some(&Some(binding.source_triangle)) {
                return Err(invalid);
            }
            let dest = face(mesh, target)?;
            for (&j, k) in source.iter().zip(dest) {
                let d = map
                    .vertex_destinations
                    .get(j as usize)
                    .and_then(|d| *d)
                    .ok_or(invalid)?;
                if !d.exact || d.vertex != k {
                    return Err(invalid);
                }
            }
            target
        } else {
            binding.source_triangle
        };
        let mats = palette_mat4s(palette);
        let mut positions = [[0.; 3]; 3];
        for (i, j) in face(mesh, output_triangle)?.into_iter().enumerate() {
            let v = mesh.vertices.get(j as usize).ok_or(invalid)?;
            let src = original[i];
            if v.joints != src.joints
                || v.weights != src.weights
                || v.uv != src.uv
                || v.s_param != src.s_param
            {
                return Err(invalid);
            }
            positions[i] = skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &mats)
                .to_array()
                .map(f64::from);
        }
        surface_barycentric(positions, positions[0]).map_err(Failure::Chart)?;
        Ok(Self {
            binding,
            level,
            output_triangle,
            positions,
        })
    }

    pub fn positions(&self) -> [[f64; 3]; 3] {
        self.positions
    }

    pub fn lookup(&self, point: [f64; 3], parity: UParity) -> Result<Outcome, Failure> {
        let b = surface_barycentric(self.positions, point).map_err(Failure::Chart)?;
        self.sample(point, b, parity)
    }

    fn sample(&self, point: [f64; 3], b: [f64; 3], parity: UParity) -> Result<Outcome, Failure> {
        let material = match &self.binding.reference {
            Reference::Leg(chart, tri) => {
                MaterialPoint::Leg(chart.lookup(tri, b, parity).map_err(Failure::Chart)?)
            }
            Reference::Patch(chart, corners) => {
                MaterialPoint::Patch(chart.lookup(corners, b, parity).map_err(Failure::Chart)?)
            }
        };
        Ok(Outcome::Mapped {
            source_triangle: self.binding.source_triangle,
            level: self.level,
            output_triangle: self.output_triangle,
            position: point,
            material,
        })
    }
}

/// Track a point using the original ordered face weights, even when the
/// target has moved. A lost face never donates its UV to another chart.
pub fn track(
    face: Result<PosedFace<'_>, Failure>,
    weights: [f64; 3],
    parity: UParity,
    legacy_uv: Option<[f64; 2]>,
) -> Outcome {
    let result = face.and_then(|f| {
        let sum: f64 = weights.iter().sum();
        if weights.iter().any(|x| !(0.0..=1.0).contains(x)) || (sum - 1.).abs() > 1e-12 {
            return Err(Failure::Chart(ChartError::InvalidWeights));
        }
        let point =
            std::array::from_fn(|k| (0..3).map(|i| weights[i] / sum * f.positions[i][k]).sum());
        // Preserve exact supplied seam weights. Inverting a rounded 3D
        // position here could move an integer repeat to the previous turn.
        f.sample(point, weights, parity)
    });
    result.unwrap_or_else(
        |reason| match legacy_uv.filter(|uv| uv.iter().all(|x| x.is_finite())) {
            Some(legacy_uv) => Outcome::LegacyUvOnly { reason, legacy_uv },
            None => Outcome::Unmapped { reason },
        },
    )
}
