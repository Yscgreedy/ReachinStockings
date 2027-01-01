//! Nominal whole-garment charts (#422). Generate once on the fitted reference,
//! then reuse the immutable addresses for every pose. This is an engineering
//! parameterization, not an inverse knitting pattern or a calibrated size.
//! The caller must version the pattern key whenever the design, reference
//! body, chart construction or cut changes. Render UVs are never sampled.
use super::{FaceDomain, FieldError, MaterialField};
use crate::{
    FaceRetention, GeneratedMesh, LodSimplificationMap, StockingAssetSet, mesher::bind_leg,
};
use glam::{DVec2, DVec3};
use reachin_body::{BodyProfile, LegSide};
use reachin_core::{
    GarmentCutTemplate, Recipe,
    leg_override::LegSide as Side,
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{
        ChartIdentity, CourseEnd, PatchKind, StitchChart, TriangleReference, UParity,
        patch::{Address, Identity, Owner, PatchChart},
    },
};
mod foot;
mod motion;
pub use motion::{MotionBinding, TrackedPoint};
mod panels;
mod partition;
mod transfer;
use partition::{Seed, seed_mesh, split};
pub use transfer::{Destination, Transfer};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Base,
    Retained(u32),
    /// Exact surviving vertex roots, but no corresponding LOD0 face.
    Rebuilt([u32; 3]),
    /// Independently generated parametric ring grid.
    Independent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub chart: usize,
    /// Maps virtual corners back to the unchanged physical triangle.
    pub barycentric: [DVec3; 3],
    pub reference: TriangleReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    UnknownOwner,
    Singular,
    UnstableTurn,
    InvalidChart,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Coverage {
    Leg(Vec<Piece>),
    /// Bounded charts. A local-* identity marks an isolated fallback.
    Panel(Box<[Address; 3]>),
    Unmapped(Missing),
}

#[derive(Debug, Clone)]
pub struct Face {
    pub origin: Origin,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Base,
    Medium,
    Coarse,
}

pub struct Garment {
    assets: StockingAssetSet,
    charts: Vec<Band>,
    faces: [Vec<Face>; 3],
    /// Original face fates, including source faces with no lower-LOD image.
    fates: [Option<Vec<FaceRetention>>; 2],
}

impl Garment {
    /// Consume the atlas after extracting a render stream for this exact mesh.
    pub fn into_assets(self) -> StockingAssetSet {
        self.assets
    }
    pub fn assets(&self) -> &StockingAssetSet {
        &self.assets
    }
    pub fn faces(&self, level: Level) -> &[Face] {
        &self.faces[level as usize]
    }
    pub fn charts(&self) -> &[Band] {
        &self.charts
    }
    pub fn mesh(&self, level: Level) -> &GeneratedMesh {
        match level {
            Level::Base => &self.assets.lod0,
            Level::Medium => &self.assets.lod1,
            Level::Coarse => &self.assets.lod2,
        }
    }
    pub fn fate(&self, level: Level, source: usize) -> Option<FaceRetention> {
        let i = (level as usize).checked_sub(1)?;
        self.fates[i].as_ref()?.get(source).copied()
    }

    /// Raw output face -> stitch address. At a region cut the upper band
    /// owns the line. Virtual diagonals within one band have the same address.
    pub fn lookup(
        &self,
        level: Level,
        face: usize,
        weights: [f64; 3],
    ) -> Result<crate::stitch_tracking::MaterialPoint, FieldError> {
        use crate::stitch_tracking::MaterialPoint;
        if weights.iter().any(|w| !(0.0..=1.0).contains(w))
            || (weights.iter().sum::<f64>() - 1.).abs() > 1e-12
        {
            return Err(FieldError::Chart(
                reachin_core::stitch_chart::ChartError::InvalidWeights,
            ));
        }
        let f = self
            .faces(level)
            .get(face)
            .ok_or(FieldError::InvalidSource)?;
        match &f.coverage {
            Coverage::Unmapped(_) => Err(FieldError::Outside),
            Coverage::Panel(c) => Ok(MaterialPoint::Patch(c[0].chart.lookup(
                c,
                weights,
                UParity::Native,
            )?)),
            Coverage::Leg(parts) => {
                let w = DVec3::from_array(weights);
                for piece in parts.iter().rev() {
                    let [a, b, c] = piece.barycentric;
                    let local = DVec3::new(w.dot(b.cross(c)), w.dot(c.cross(a)), w.dot(a.cross(b)))
                        / a.dot(b.cross(c));
                    if local.min_element() < -1e-12 {
                        continue;
                    }
                    let local = local.max(DVec3::ZERO);
                    let bary = (local / local.element_sum()).to_array();
                    return Ok(MaterialPoint::Leg(self.charts[piece.chart].chart.lookup(
                        &piece.reference,
                        bary,
                        UParity::Native,
                    )?));
                }
                Err(FieldError::Outside)
            }
        }
    }

    /// Bind a regional chart to the physical corners at this level. Passing
    /// one face restricts lookup at overlapping projections or shared edges.
    pub fn field(
        &self,
        level: Level,
        chart: usize,
        only: Option<usize>,
    ) -> Result<MaterialField<'_>, FieldError> {
        let band = self.charts.get(chart).ok_or(FieldError::InvalidSource)?;
        let mesh = self.mesh(level);
        let mut field = MaterialField::new(band.chart.clone(), chart as u32, mesh);
        let faces = self.faces(level);
        let range = match only {
            Some(i) if i < faces.len() => i..i + 1,
            Some(_) => return Err(FieldError::InvalidSource),
            None => 0..faces.len(),
        };
        for i in range {
            if let Coverage::Leg(pieces) = &faces[i].coverage {
                for piece in pieces.iter().filter(|p| p.chart == chart) {
                    field.add_triangle(
                        i,
                        mesh.indices.as_chunks::<3>().0[i],
                        FaceDomain {
                            side: band.side,
                            chart: chart as u32,
                        },
                        &piece.reference,
                    )?;
                    field.cells.last_mut().unwrap().clip = Some(Box::new(piece.barycentric));
                }
            }
        }
        Ok(field)
    }
}

pub struct Band {
    pub side: LegSide,
    pub chart: StitchChart,
    pub low: f64,
    pub high: f64,
}

fn product_side(side: LegSide) -> Side {
    match side {
        LegSide::Left => Side::Left,
        LegSide::Right => Side::Right,
    }
}

// Same anatomical breakpoints as the reference-chart diagnostic. The
// authored welt takes precedence, including on short and open-toe cuts.
fn bands(recipe: &Recipe, key: &AssetRef) -> Result<Vec<Band>, String> {
    let s = &recipe.silhouette;
    let [lo, hi] = s.coverage_bounds().map(f64::from);
    let spec = &recipe.industrial;
    spec.validate()?;
    if !lo.is_finite() || !hi.is_finite() || hi <= lo || !s.welt_height.is_finite() {
        return Err("invalid chart extent".into());
    }
    let cuff = if s.has_welt() {
        (hi - f64::from(s.welt_height)).clamp(lo, hi)
    } else {
        hi
    };
    let total = spec.relaxed_length_mm;
    let mut out = Vec::new();
    for side in [LegSide::Left, LegSide::Right] {
        let mut low = lo;
        for (region, end) in [
            (Region::Foot, 0.14_f64),
            (Region::Ankle, 0.25),
            (Region::Calf, 0.45),
            (Region::Knee, 0.58),
            (Region::Shaft, 1.),
            (Region::Cuff, hi),
        ] {
            let high = if region == Region::Cuff {
                hi
            } else {
                end.min(cuff)
            };
            if high <= low {
                continue;
            }
            let length_mm = total * (high - low) / (hi - lo);
            let circumference_mm = spec.relaxed_circumference_mm;
            let rest = RestRegion {
                dimensions: Dimensions {
                    region,
                    start_mm: total * (low - lo) / (hi - lo),
                    length_mm,
                    circumference_mm,
                },
                needles: ((circumference_mm * spec.wales_per_cm / 10.).round() as u32)
                    .max(1)
                    .try_into()
                    .unwrap(),
                courses: ((length_mm * spec.courses_per_cm / 10.).round() as u32)
                    .max(1)
                    .try_into()
                    .unwrap(),
            };
            let chart = StitchChart::try_new(
                ChartIdentity {
                    piece_id: "garment".into(),
                    side: product_side(side),
                    chart_id: format!("nominal-{region:?}"),
                    region,
                    mapping_version: 3,
                },
                key.clone(),
                rest,
                CourseEnd::Closed,
            )
            .map_err(|e| format!("invalid band: {e:?}"))?;
            out.push(Band {
                side,
                chart,
                low,
                high,
            });
            low = high;
        }
    }
    Ok(out)
}

// Each hard-join triangle receives a separate bounded planar development.
// Local dimensions follow fitted edge lengths, not measured relaxed lengths.
fn panel(
    owner: Owner,
    p: [DVec3; 3],
    key: &AssetRef,
    level: Level,
    i: usize,
    recipe: &Recipe,
) -> Result<Coverage, Missing> {
    let a = p[1] - p[0];
    let b = p[2] - p[0];
    let x = a.normalize().dot(b);
    let y = a.cross(b).length() / a.length();
    let start = x.min(0.);
    let w = a.length().max(x) - start;
    if !w.is_finite() || !y.is_finite() || w <= 0. || y <= 1e-12 {
        return Err(Missing::Singular);
    }
    let counts = [
        (w * 100. * recipe.industrial.wales_per_cm).round().max(1.) as u32,
        (y * 100. * recipe.industrial.courses_per_cm)
            .round()
            .max(1.) as u32,
    ];
    let patch = PatchChart::new(
        Identity {
            piece_id: "garment".into(),
            chart_id: format!("local-{level:?}-{i}"),
            mapping_version: 3,
            rest_pattern: key.clone(),
            owner,
        },
        counts,
        [1000. * w, 1000. * y],
    )
    .map_err(|_| Missing::InvalidChart)?;
    let corner = |u: f64, v: f64| {
        patch
            .from_indices([
                ((u - start) / w).clamp(0., 1.) * f64::from(counts[0]),
                v * f64::from(counts[1]),
            ])
            .map_err(|_| Missing::InvalidChart)
    };
    let corners = [corner(0., 0.)?, corner(a.length(), 0.)?, corner(x, 1.)?];
    patch
        .lookup(&corners, [1., 0., 0.], UParity::Native)
        .map_err(|_| Missing::Singular)?;
    Ok(Coverage::Panel(Box::new(corners)))
}

struct Builder<'a> {
    recipe: &'a Recipe,
    key: &'a AssetRef,
    charts: &'a [Band],
    saddle: Option<panels::Saddle>,
}

impl Builder<'_> {
    fn cover(
        &self,
        level: Level,
        i: usize,
        seed: [Seed; 3],
        cap: bool,
    ) -> Result<Coverage, Missing> {
        let p = seed.map(|v| v.p);
        let side = seed[0]
            .side
            .filter(|&s| seed.iter().all(|v| v.side == Some(s)));
        if cap || seed.iter().all(|s| s.tip.is_some()) {
            if seed.iter().any(|s| s.tip.is_some())
                && let Ok(c) = panels::toe(
                    side.ok_or(Missing::UnknownOwner)?,
                    seed,
                    self.key,
                    self.recipe,
                )
            {
                return Ok(c);
            }
            return panel(
                Owner::Toe(product_side(side.ok_or(Missing::UnknownOwner)?)),
                p,
                self.key,
                level,
                i,
                self.recipe,
            );
        }
        if side.is_none()
            && self.recipe.silhouette.cut_type == reachin_core::CutType::Pantyhose
            && seed.iter().all(|v| v.shared || v.side.is_some())
        {
            if let Some(s) = &self.saddle
                && let Ok(c) = s.project(seed, self.key, self.recipe)
            {
                return Ok(c);
            }
            return panel(Owner::SharedCrotch, p, self.key, level, i, self.recipe);
        }
        let side = side.ok_or(Missing::UnknownOwner)?;
        match split(seed, side, self.charts) {
            Err(Missing::UnstableTurn) if seed.iter().all(|v| v.toe) => panel(
                Owner::Toe(product_side(side)),
                p,
                self.key,
                level,
                i,
                self.recipe,
            ),
            result => result.map(Coverage::Leg),
        }
    }

    fn lower(
        &self,
        level: Level,
        mesh: &GeneratedMesh,
        base: &GeneratedMesh,
        source: &[Seed],
        faces: &[Face],
        map: Option<&LodSimplificationMap>,
    ) -> Result<Vec<Face>, String> {
        let Some(map) = map else {
            let seeds = seed_mesh(mesh);
            return Ok(mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let v = t.map(|j| seeds[j as usize]);
                    let cap = !self.recipe.silhouette.open_toe && v.iter().any(|s| s.s <= 1e-6);
                    Face {
                        origin: Origin::Independent,
                        coverage: self
                            .cover(level, i, v, cap)
                            .unwrap_or_else(Coverage::Unmapped),
                    }
                })
                .collect());
        };
        let mut roots = vec![None; mesh.vertices.len()];
        for (id, dst) in map.vertex_destinations.iter().enumerate() {
            if let Some(d) = dst
                && d.exact
                && roots[d.vertex as usize].replace(id as u32).is_some()
            {
                return Err("duplicate LOD root".into());
            }
        }
        let mut out = Vec::new();
        for (i, t) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] = t.map(|j| roots[j as usize]) else {
                return Err("missing LOD root".into());
            };
            let ids = [a, b, c];
            if let Some(f) = map.output_face_origin[i] {
                if base.indices.as_chunks::<3>().0[f as usize] != ids
                    || map.face_retentions[f as usize]
                        != (FaceRetention::Retained {
                            output_triangle: i as u32,
                        })
                {
                    return Err("LOD winding mismatch".into());
                }
                out.push(Face {
                    origin: Origin::Retained(f),
                    coverage: faces[f as usize].coverage.clone(),
                });
            } else {
                let v = ids.map(|j| source[j as usize]);
                let cap = v.iter().any(|s| s.cap);
                out.push(Face {
                    origin: Origin::Rebuilt(ids),
                    coverage: self
                        .cover(level, i, v, cap)
                        .unwrap_or_else(Coverage::Unmapped),
                });
            }
        }
        Ok(out)
    }
}

/// Produce mesh and charts atomically so provenance cannot be mixed between
/// bodies. The nominal partition covers the stocking shell, not accessories.
pub fn generate(recipe: &Recipe, body: &dyn BodyProfile, key: AssetRef) -> Result<Garment, String> {
    build(recipe, body, key, false)
}

/// Experimental preview only. Keep the constructor toe closure and its
/// neighborhood, and shade surviving roots with the original smooth normals.
/// This can increase lower LOD triangle counts. Contact uses the regular mesh.
pub fn generate_preview(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    key: AssetRef,
) -> Result<Garment, String> {
    build(recipe, body, key, true)
}

fn build(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    key: AssetRef,
    stable: bool,
) -> Result<Garment, String> {
    let stable = stable
        && !recipe
            .industrial
            .tension
            .as_ref()
            .is_some_and(|t| t.contact);
    let charts = bands(recipe, &key)?;
    let mut trace = crate::toe_closure::BuildTrace::default();
    let mut diagnostic = crate::toe_closure::ToeClosureDiagnostic::default();
    let mut prov = None;
    let mut assets = crate::mesher::build_unsolved_with_provenance(
        recipe,
        body,
        Some(&mut diagnostic),
        None,
        Some(&mut prov),
        Some(&mut trace),
        stable && !recipe.silhouette.open_toe,
    );
    let prov = prov.ok_or("missing material provenance")?;
    let builder = Builder {
        recipe,
        key: &key,
        charts: &charts,
        saddle: panels::Saddle::new(&assets.lod0),
    };
    let mut seeds = seed_mesh(&assets.lod0);
    let tris = assets.lod0.indices.as_chunks::<3>().0;
    for (tri, &toe) in tris.iter().zip(&prov.lod0_toe_cap_faces) {
        if toe {
            for &id in tri {
                seeds[id as usize].toe = true;
            }
        }
    }
    let roots = foot::relax(&assets.lod0, &mut seeds, &trace);
    if recipe.silhouette.cut_type == reachin_core::CutType::Pantyhose
        && let Some(s) = &builder.saddle
    {
        s.smooth(&assets, &prov, &mut seeds, &roots);
    }
    if prov.lod1.is_none() {
        for v in &mut seeds {
            v.cap = !recipe.silhouette.open_toe && v.s <= 1e-6;
        }
    }
    let base: Vec<_> = tris
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let v = t.map(|j| seeds[j as usize]);
            Face {
                origin: Origin::Base,
                coverage: builder
                    .cover(Level::Base, i, v, v.iter().any(|s| s.cap))
                    .unwrap_or_else(Coverage::Unmapped),
            }
        })
        .collect();
    let medium = builder.lower(
        Level::Medium,
        &assets.lod1,
        &assets.lod0,
        &seeds,
        &base,
        prov.lod1.as_ref(),
    )?;
    let coarse = builder.lower(
        Level::Coarse,
        &assets.lod2,
        &assets.lod0,
        &seeds,
        &base,
        prov.lod2.as_ref(),
    )?;
    crate::mesher::solve_assets_contact(recipe, &mut assets);
    if stable && assets.contact.is_none() {
        for (mesh, map) in [
            (&mut assets.lod1, prov.lod1.as_ref()),
            (&mut assets.lod2, prov.lod2.as_ref()),
        ] {
            let Some(map) = map else { continue };
            for (root, dest) in assets.lod0.vertices.iter().zip(&map.vertex_destinations) {
                if let Some(dest) = dest
                    && dest.exact
                {
                    mesh.vertices[dest.vertex as usize].normal = root.normal;
                }
            }
        }
    }
    Ok(Garment {
        assets,
        charts,
        faces: [base, medium, coarse],
        fates: [
            prov.lod1.map(|m| m.face_retentions),
            prov.lod2.map(|m| m.face_retentions),
        ],
    })
}
