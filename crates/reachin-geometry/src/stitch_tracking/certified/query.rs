//! Sparse native queries on one trusted, explicitly authored patch.
use super::{Weights, axis_differences, det};
use crate::{
    AssetProvenance, StockingAssetSet,
    stitch_tracking::{Binding, Failure, Level, PosedFace, Reference},
};
use reachin_body::pose::SkinPalette;
use reachin_core::stitch_chart::{ChartError, UParity, patch::Address};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchQueryError {
    Binding(Failure),
    Chart(ChartError),
    Outside,
    Overlap,
    /// The sole material hit is not the authoritative original face.
    WrongSource,
    /// Arithmetic overflow, unsupported weights or an inexact round trip.
    Unproven,
}

#[derive(Debug, PartialEq)]
pub struct PatchHit {
    pub source_triangle: u32,
    pub vertices: [u32; 3],
    pub level: Level,
    pub output_triangle: u32,
    pub weights: [f64; 3],
    pub position: [f64; 3],
    pub address: Address,
}

// Only a strict, exact outside sign can discard a candidate. In particular,
// an unsupported ratio on a second face cannot silently resolve an overlap.
fn contains(refs: [&Address; 4]) -> Result<Option<[f64; 3]>, PatchQueryError> {
    use PatchQueryError::Unproven;
    let [x, y] = [refs.map(|r| r.needle), refs.map(|r| r.course)]
        .map(|axis| axis_differences(axis.map(|v| (i128::from(v.index), v.fraction))));
    let [a, b, p] = x.ok_or(Unproven)?;
    let [c, d, q] = y.ok_or(Unproven)?;
    let denominator = det(a, b, c, d).ok_or(Unproven)?;
    let u = det(p, b, q, d).ok_or(Unproven)?;
    let v = det(a, p, c, q).ok_or(Unproven)?;
    let t = denominator
        .checked_sub(u)
        .and_then(|n| n.checked_sub(v))
        .ok_or(Unproven)?;
    if denominator == 0 {
        return Err(Unproven);
    }
    if [t, u, v]
        .iter()
        .any(|&n| n != 0 && n.signum() != denominator.signum())
    {
        return Ok(None);
    }
    Weights::solve([a, b, p], [c, d, q])
        .and_then(Weights::dyadic)
        .map(Some)
        .ok_or(Unproven)
}

/// Supply the trusted original binding plus every other authored LOD0 face
/// on that patch, once each, from the same generation. Completeness cannot
/// be inferred from skinning. Check uniqueness before filtering by retention.
/// No XYZ search, reflected coordinates, rebuilt faces or legacy UV fallback.
pub fn locate_patch(
    assets: &StockingAssetSet,
    provenance: &AssetProvenance,
    palette: &SkinPalette,
    level: Level,
    original: &Binding<'_>,
    others: &[Binding<'_>],
    expected: &Address,
) -> Result<PatchHit, PatchQueryError> {
    use PatchQueryError::*;
    let mut seen = std::collections::HashSet::new();
    let mut hit = None;
    for candidate in std::iter::once(original).chain(others) {
        if !seen.insert(candidate.source_triangle) {
            return Err(Overlap);
        }
        let Reference::Patch(chart, corners) = &candidate.reference else {
            return Err(Chart(ChartError::UnsupportedPatch));
        };
        if *chart != &expected.chart {
            return Err(Chart(ChartError::IdentityMismatch));
        }
        PosedFace::bind(assets, provenance, candidate, Level::Lod0, palette).map_err(Binding)?;
        chart
            .lookup(corners, [1., 0., 0.], UParity::Native)
            .map_err(Chart)?;
        let [a, b, c] = corners.each_ref();
        if let Some(weights) = contains([a, b, c, expected])? {
            if hit.is_some() {
                return Err(Overlap);
            }
            if chart.lookup(corners, weights, UParity::Native).map_err(Chart)? != *expected {
                return Err(Unproven);
            }
            hit = Some((candidate.source_triangle, weights));
        }
    }
    let (source_triangle, weights) = hit.ok_or(Outside)?;
    if source_triangle != original.source_triangle {
        return Err(WrongSource);
    }
    let target = PosedFace::bind(assets, provenance, original, level, palette).map_err(Binding)?;
    let position = std::array::from_fn(|k| {
        (0..3).map(|j| weights[j] * target.positions[j][k]).sum()
    });
    target.verify_patch_point(position, expected).map_err(|_| Unproven)?;
    Ok(PatchHit {
        source_triangle,
        vertices: original.vertices,
        level,
        output_triangle: target.output_triangle,
        weights,
        position,
        address: expected.clone(),
    })
}
