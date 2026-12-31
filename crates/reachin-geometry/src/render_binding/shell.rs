//! One-way binding for the decimated garment shells (#422 D1).
//!
//! Only the simulation owns the solver. A snapshot can be read by any number
//! of render budgets, without advancing the solver or changing contact state.
//! The atlas, skeleton and physical mesh come from the same construction.
//! Independent ring grids have no exact collapse roots and stay on LOD0.
use super::{PhysicalFrameSnapshot, RenderSurfaceBinding};
use crate::{
    GeneratedMesh,
    dynamics::LocalDynamicSolver,
    material_field::garment::{Face, Garment, Level, Origin, generate_preview},
};
use reachin_body::BodyProfile;
use reachin_core::{Recipe, dynamics::MotionPhase, product::AssetRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unbound {
    IndependentGrid,
    InvalidTopology,
    ConflictingRoot,
    MissingRoot,
}

/// Map draw vertex IDs (including UV seam copies) to original *vertex* IDs,
/// never to solver node IDs. The solver alone owns its welded node order.
fn bind_roots(
    base: &GeneratedMesh,
    draw: &GeneratedMesh,
    faces: &[Face],
) -> Result<Vec<u32>, Unbound> {
    if draw.indices.is_empty() || draw.indices.len() != 3 * faces.len() {
        return Err(Unbound::InvalidTopology);
    }
    let mut roots = vec![None; draw.vertices.len()];
    let mut owner = vec![None; base.vertices.len()];
    let source = base.indices.as_chunks::<3>().0;
    for (face, tri) in faces.iter().zip(draw.indices.as_chunks::<3>().0) {
        let ids = match face.origin {
            Origin::Retained(id) => *source.get(id as usize).ok_or(Unbound::InvalidTopology)?,
            Origin::Rebuilt(ids) => ids,
            Origin::Independent => return Err(Unbound::IndependentGrid),
            Origin::Base => return Err(Unbound::InvalidTopology),
        };
        if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
            return Err(Unbound::InvalidTopology);
        }
        for (&dst, src) in tri.iter().zip(ids) {
            let root = roots
                .get_mut(dst as usize)
                .ok_or(Unbound::InvalidTopology)?;
            let slot = owner
                .get_mut(src as usize)
                .ok_or(Unbound::InvalidTopology)?;
            if root.replace(src).is_some_and(|old| old != src)
                || slot.replace(dst).is_some_and(|old| old != dst)
            {
                return Err(Unbound::ConflictingRoot);
            }
        }
    }
    roots
        .into_iter()
        .map(|r| r.ok_or(Unbound::MissingRoot))
        .collect()
}

/// Validated gather maps. Keep these alongside the exact assets they came
/// from. A missing map disables only that render budget.
pub struct ShellBindings([Result<Vec<u32>, Unbound>; 2]);

impl ShellBindings {
    pub fn from_garment(garment: &Garment) -> Self {
        let physical = garment.mesh(Level::Base);
        Self(
            [Level::Medium, Level::Coarse]
                .map(|l| bind_roots(physical, garment.mesh(l), garment.faces(l))),
        )
    }

    /// UV-only path. Capture collapse provenance without requiring an atlas.
    pub fn generate(recipe: &Recipe, body: &dyn BodyProfile) -> (crate::StockingAssetSet, Self) {
        let (assets, provenance) = crate::generate_stocking_assets_with_provenance(recipe, body);
        let maps = [
            (&assets.lod1, provenance.lod1),
            (&assets.lod2, provenance.lod2),
        ]
        .map(|(mesh, map)| {
            let map = map.ok_or(Unbound::IndependentGrid)?;
            if mesh.indices.is_empty()
                || map.vertex_destinations.len() != assets.lod0.vertices.len()
            {
                return Err(Unbound::InvalidTopology);
            }
            let mut roots = vec![None; mesh.vertices.len()];
            for (id, dst) in map.vertex_destinations.into_iter().enumerate() {
                if let Some(dst) = dst
                    && dst.exact
                {
                    let slot = roots
                        .get_mut(dst.vertex as usize)
                        .ok_or(Unbound::InvalidTopology)?;
                    if slot.replace(id as u32).is_some() {
                        return Err(Unbound::ConflictingRoot);
                    }
                }
            }
            roots
                .into_iter()
                .map(|r| r.ok_or(Unbound::MissingRoot))
                .collect()
        });
        (assets, Self(maps))
    }

    pub fn roots(&self, level: Level) -> Result<Option<&[u32]>, Unbound> {
        let map = match level {
            Level::Base => return Ok(None),
            Level::Medium => &self.0[0],
            Level::Coarse => &self.0[1],
        };
        map.as_deref().map(Some).map_err(|e| *e)
    }
}

pub struct ShellDynamics {
    garment: Garment,
    solver: LocalDynamicSolver,
    base: RenderSurfaceBinding,
    lower: ShellBindings,
}

impl ShellDynamics {
    /// Opt-in CPU preview. A disabled recipe never starts a simulation.
    pub fn new(recipe: &Recipe, body: &dyn BodyProfile, key: AssetRef) -> Result<Self, String> {
        let cfg = recipe
            .industrial
            .dynamics
            .filter(|c| c.enabled)
            .ok_or("local dynamics disabled")?;
        cfg.validate()?;
        let garment = generate_preview(recipe, body, key)?;
        let physical = garment.mesh(Level::Base);
        let base =
            RenderSurfaceBinding::bind_same_mesh(physical, None).map_err(|e| e.to_string())?;
        let lower = ShellBindings::from_garment(&garment);
        let solver = LocalDynamicSolver::new(garment.assets(), body.skeleton(), recipe, cfg);
        Ok(Self {
            garment,
            solver,
            base,
            lower,
        })
    }

    pub fn garment(&self) -> &Garment {
        &self.garment
    }

    /// Render requests have no timestep parameter.
    pub fn step(&mut self, dt_sec: f32) -> Result<MotionPhase, String> {
        if !dt_sec.is_finite() || dt_sec <= 0. {
            return Err("expected finite positive timestep".into());
        }
        Ok(self.solver.step(dt_sec))
    }

    pub fn capture(&self) -> Result<ShellFrame<'_>, String> {
        let physical = self.garment.mesh(Level::Base);
        let state = self.solver.capture_physical_frame(physical)?;
        // Reuse #114's checked identity path once per frame. The lower
        // shells gather its smooth normals even across rebuilt faces.
        let mut posed = physical.clone();
        self.base
            .transfer_frame(&state, &mut posed)
            .map_err(|e| e.to_string())?;
        Ok(ShellFrame {
            state,
            posed,
            garment: &self.garment,
            lower: &self.lower,
        })
    }
}

/// Cannot be assembled from a foreign snapshot with a coincident vertex count.
pub struct ShellFrame<'a> {
    state: PhysicalFrameSnapshot,
    posed: GeneratedMesh,
    garment: &'a Garment,
    lower: &'a ShellBindings,
}

/// Owned output in the requested render order or an explicit full LOD0
/// fallback. Positions are already posed. UVs and topology belong to the
/// selected shell. Tangents are projected onto the physical normal plane.
/// Rest skin attributes must not be reapplied to the posed positions.
pub struct PosedShell {
    pub level: Level,
    pub fallback: Option<Unbound>,
    pub mesh: GeneratedMesh,
    /// Gathered physical samples, not a contact solve on rebuilt triangles.
    pub gaps_m: Vec<f32>,
    pub strain_metrics: Vec<[f32; 4]>,
}

impl ShellFrame<'_> {
    pub fn physical(&self) -> &PhysicalFrameSnapshot {
        &self.state
    }

    /// None means identity. Never use approximate material lookup as a
    /// physical binding, even when the chart returns a unique nearby hit.
    pub fn roots(&self, level: Level) -> Result<Option<&[u32]>, Unbound> {
        self.lower.roots(level)
    }

    pub fn render(&self, level: Level) -> PosedShell {
        let mapping = self.roots(level);
        let Ok(Some(roots)) = mapping else {
            return PosedShell {
                level: Level::Base,
                fallback: mapping.err(),
                mesh: self.posed.clone(),
                gaps_m: self.state.gaps_m.clone(),
                strain_metrics: self.state.strain_metrics.clone(),
            };
        };
        let mut mesh = self.garment.mesh(level).clone();
        let mut gaps_m = Vec::with_capacity(roots.len());
        let mut strain_metrics = Vec::with_capacity(roots.len());
        for (v, &id) in mesh.vertices.iter_mut().zip(roots) {
            let i = id as usize;
            let source = &self.posed.vertices[i];
            v.position = source.position;
            v.normal = source.normal;
            v.tangent = source.tangent;
            gaps_m.push(self.state.gaps_m[i]);
            strain_metrics.push(self.state.strain_metrics[i]);
        }
        PosedShell {
            level,
            fallback: None,
            mesh,
            gaps_m,
            strain_metrics,
        }
    }
}

#[cfg(test)]
mod tests;
