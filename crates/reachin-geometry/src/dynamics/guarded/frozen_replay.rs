//! Independent, prescribed source pose replay of a certified static rim.
//! No forces, VBD, re-triangulation, material-history integration or host ABI.
use super::*;
pub use crate::envelope::resampled_rim::{
    material_handoff::{
        MaterialTriangle, NominalMassContribution, NominalMaterialReference, NominalNodeMass,
        OriginalMaterialFace, PhysicalMaterialFace, SourceIdentity, WornBindMetric,
    },
    replay::{ReplayGeometry, SourceSupport},
};
use crate::{
    SourceFaceReference,
    dynamics::{Loading, SEQUENCE_DURATION_SEC, evaluate_loading_palette},
    envelope::resampled_rim::replay::{freeze_supports, replay_geometry},
};
use glam::Mat4;
use initial_resample::PhysicalCandidate;
use reachin_body::Skeleton;
use reachin_core::{PoseParams, dynamics::DynamicRegion};
use sha2::{Digest, Sha256};

pub mod endpoint_contact;

const MAX_ATTEMPTS: usize = 8;
const MAX_STEP_SEC: f32 = 1. / 30.;
const START_ERROR_M: f64 = 1e-6;

fn hash_mesh(h: &mut Sha256, m: &GeneratedMesh) {
    h.update((m.vertices.len() as u64).to_le_bytes());
    for v in &m.vertices {
        for x in v
            .position
            .into_iter()
            .chain(v.normal)
            .chain(v.tangent)
            .chain(v.uv)
            .chain([v.stretch, v.s_param])
            .chain(v.weights)
        {
            h.update(x.to_bits().to_le_bytes());
        }
        for x in v.joints {
            h.update(x.to_le_bytes());
        }
    }
    h.update((m.indices.len() as u64).to_le_bytes());
    for x in &m.indices {
        h.update(x.to_le_bytes());
    }
}
fn body_hash(body: &GeneratedMesh) -> [u8; 32] {
    let mut h = Sha256::new();
    hash_mesh(&mut h, body);
    h.finalize().into()
}
fn chart_hash(
    chart: &GeneratedMesh,
    ancestors: &[SourceFaceReference],
    physical: &[u32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    hash_mesh(&mut h, chart);
    h.update((ancestors.len() as u64).to_le_bytes());
    for s in ancestors {
        h.update(s.source_triangle.to_le_bytes());
        for v in s.source_vertices {
            h.update(v.to_le_bytes());
        }
        for w in s.barycentric.into_iter().flatten() {
            h.update(w.to_bits().to_le_bytes());
        }
    }
    h.update((physical.len() as u64).to_le_bytes());
    for v in physical {
        h.update(v.to_le_bytes());
    }
    h.finalize().into()
}

fn physical_hash(frozen: &PhysicalCandidate, supports: &[SourceSupport]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update((supports.len() as u64).to_le_bytes());
    for s in supports {
        h.update(s.source_triangle.to_le_bytes());
        for v in s.source_vertices {
            h.update(v.to_le_bytes());
        }
        for w in s.barycentric {
            h.update(w.to_bits().to_le_bytes());
        }
    }
    h.update((frozen.retained_ids.len() as u64).to_le_bytes());
    for v in &frozen.retained_ids {
        h.update(v.to_le_bytes());
    }
    h.update((frozen.faces.len() as u64).to_le_bytes());
    for (f, dense) in frozen.faces.iter().zip(frozen.envelope.faces()) {
        h.update(f.stable_id.to_le_bytes());
        for v in f.stable_vertices.into_iter().chain(*dense) {
            h.update(v.to_le_bytes());
        }
        let overlaps = f.overlay.as_deref().unwrap_or_default();
        h.update((overlaps.len() as u64).to_le_bytes());
        for o in overlaps {
            h.update((o.old_face as u64).to_le_bytes());
            h.update(o.source_triangle.to_le_bytes());
            for v in o.source_vertices {
                h.update(v.to_le_bytes());
            }
            h.update(o.reference_area_m2.to_bits().to_le_bytes());
            h.update((o.source_weights.len() as u64).to_le_bytes());
            for w in o
                .source_weights
                .iter()
                .chain(&o.old_weights)
                .chain(&o.new_weights)
                .flatten()
            {
                h.update(w.to_bits().to_le_bytes());
            }
        }
    }
    h.update((frozen.retired.len() as u64).to_le_bytes());
    for p in &frozen.retired {
        h.update(p.stable_id.to_le_bytes());
        for v in p.replacement_edge {
            h.update(v.to_le_bytes());
        }
        h.update(p.t.to_bits().to_le_bytes());
    }
    h.update((frozen.arcs.len() as u64).to_le_bytes());
    for a in &frozen.arcs {
        h.update((a.original_chain.len() as u64).to_le_bytes());
        for v in &a.original_chain {
            h.update(v.to_le_bytes());
        }
        for x in [
            a.original_reference_length_m,
            a.replacement_reference_length_m,
        ] {
            h.update(x.to_bits().to_le_bytes());
        }
    }
    h.finalize().into()
}

pub struct ReplayFrame {
    pub time_sec: f32,
    pub pose: PoseParams,
    pub geometry: ReplayGeometry,
    body: GeneratedMesh,
    palette: [Mat4; 16],
}
impl ReplayFrame {
    pub fn body(&self) -> &GeneratedMesh {
        &self.body
    }
}

#[derive(Debug, PartialEq)]
pub struct ReplayAttempt {
    pub target_sec: f32,
    pub verdict: Verdict,
    /// Includes an endpoint-geometry or proxy refusal when no full sweep
    /// could be performed. Such a refusal is Unknown, not a clear scene.
    pub refusal: Option<String>,
    pub report: Option<Report>,
}
#[derive(Debug, PartialEq)]
pub struct ReplayOutcome {
    /// Signed actual change in time, zero on complete rejection.
    pub advanced_sec: f32,
    pub attempts: Vec<ReplayAttempt>,
}

pub struct FrozenRimReplay {
    recipe: Recipe,
    layer: Layer,
    region: DynamicRegion,
    reference: Reference,
    template: GeneratedMesh,
    skeleton: Skeleton,
    proxy: proxy::Proxy,
    frozen: PhysicalCandidate,
    supports: Vec<SourceSupport>,
    identity: SourceIdentity,
    current: ReplayFrame,
}

fn posed_body(template: &GeneratedMesh, mats: &[Mat4; 16]) -> GeneratedMesh {
    let mut body = template.clone();
    for v in &mut body.vertices {
        v.position = skin_point(Vec3::from(v.position), &v.joints, &v.weights, mats).to_array();
    }
    body
}

impl FrozenRimReplay {
    /// Freeze exactly one successfully resampled neutral source. No fallback
    /// to the old rejected cloth, repair beyond budget or pressure changes.
    pub fn new(
        recipe: &Recipe,
        layer: Layer,
        region: DynamicRegion,
        repair_limit_m: f64,
        protected: &[u32],
    ) -> Result<Self, String> {
        let source =
            initial_resample::neutral_source(recipe, &layer, repair_limit_m, None, protected)?;
        let outcome = initial_resample::resample_source(recipe, &layer, None, protected, &source)?;
        let frozen = outcome
            .accepted
            .ok_or_else(|| format!("no certified static rim: {:?}", outcome.refusals))?;
        let initial_resample::NeutralResampleSource {
            reference,
            body: template,
            proxy,
            envelope: _,
        } = source;
        let supports = freeze_supports(&reference, &template)?;
        for p in &frozen.retired {
            if supports[p.stable_id as usize]
                .barycentric
                .iter()
                .filter(|&&w| w > 0.)
                .count()
                != 2
            {
                return Err("retired support is not a direct cut edge".into());
            }
        }
        let (chart, _, ancestors, physical) = reference.chart();
        let identity = SourceIdentity {
            body_sha256: body_hash(&template),
            chart_sha256: chart_hash(chart, ancestors, physical),
            physical_sha256: physical_hash(&frozen, &supports),
        };
        let profile = BodySource::Bundled(recipe.pose.mannequin).load()?;
        let skeleton = profile.skeleton().clone();
        let (pose, _, pal) =
            evaluate_loading_palette(&skeleton, &recipe.pose, region, 0., Loading::Direct);
        let palette = palette_mat4s(&pal);
        let body = posed_body(&template, &palette);
        if body.vertices.iter().zip(&template.vertices).any(|(a, b)| {
            let d = Vec3::from(a.position)
                .as_dvec3()
                .distance(Vec3::from(b.position).as_dvec3());
            !d.is_finite() || d > START_ERROR_M
        }) {
            return Err("motion A-pose differs from bind by more than 1 µm".into());
        }
        let geometry = replay_geometry(
            &reference,
            recipe,
            &frozen,
            &supports,
            &body,
            layer.stand_off_m,
        )?;
        // Even the first tiny f32 bind-to-motion difference needs a full
        // sweep. The original static rim was already independently gated.
        let frame = ReplayFrame {
            time_sec: 0.,
            pose,
            geometry,
            body,
            palette,
        };
        let scene = Self {
            recipe: recipe.clone(),
            layer,
            region,
            reference,
            template,
            skeleton,
            proxy,
            frozen,
            supports,
            identity,
            current: frame,
        };
        let faces = scene.proxy.source_sweep(
            &scene.template,
            &scene.template,
            &scene.current.body,
            None,
            &scene.current.palette,
            scene.layer.policy.air_m,
        )?;
        let report = scene.certify(
            faces,
            &scene.frozen.envelope,
            &scene.current.geometry.envelope,
        );
        if report.verdict != Verdict::CertifiedClear
            || !initial_resample::independent_static(
                &scene.current.geometry.envelope,
                &scene.current.body,
            )
        {
            return Err("motion bind transition not fully certified".into());
        }
        Ok(scene)
    }

    pub fn source_identity(&self) -> &SourceIdentity {
        &self.identity
    }
    pub fn frozen(&self) -> &PhysicalCandidate {
        &self.frozen
    }
    pub fn supports(&self) -> &[SourceSupport] {
        &self.supports
    }
    pub fn current(&self) -> &ReplayFrame {
        &self.current
    }

    /// Derived from the immutable neutral reference, not the moving replay
    /// frame. A separate nominal receipt; never changes accepted motion.
    pub fn nominal_material_reference(&self) -> Result<NominalMaterialReference, &'static str> {
        crate::envelope::resampled_rim::material_handoff::build(
            &self.reference,
            &self.recipe,
            &self.frozen,
            self.layer.stand_off_m,
            &self.identity,
        )
    }

    /// Verification-only. Outstanding snapshots cannot be applied to a
    /// same-sized but different body, weights, source chart or ancestry.
    pub fn verify_sources(
        &self,
        body: &GeneratedMesh,
        chart: &GeneratedMesh,
        ancestors: &[SourceFaceReference],
        physical: &[u32],
    ) -> Result<(), String> {
        if body_hash(body) != self.identity.body_sha256
            || chart_hash(chart, ancestors, physical) != self.identity.chart_sha256
        {
            return Err("frozen replay source identity mismatch".into());
        }
        Ok(())
    }

    fn trial(&self, target: f32) -> Result<ReplayFrame, String> {
        let (pose, _, pal) = evaluate_loading_palette(
            &self.skeleton,
            &self.recipe.pose,
            self.region,
            target,
            Loading::Direct,
        );
        let palette = palette_mat4s(&pal);
        let body = posed_body(&self.template, &palette);
        let geometry = replay_geometry(
            &self.reference,
            &self.recipe,
            &self.frozen,
            &self.supports,
            &body,
            self.layer.stand_off_m,
        )?;
        Ok(ReplayFrame {
            time_sec: target,
            pose,
            geometry,
            body,
            palette,
        })
    }

    fn certify(
        &self,
        mut faces: Vec<Face>,
        a: &crate::envelope::Envelope,
        b: &crate::envelope::Envelope,
    ) -> Report {
        let (hard_m, activation_m) = radii(a.offsets(), b.offsets());
        for (i, &t) in a.faces().iter().enumerate() {
            let f = &self.frozen.faces[i];
            faces.push(Face {
                id: Id {
                    piece_id: self.layer.piece_id,
                    primitive_id: f.stable_id,
                },
                physical_vertex_id: f.stable_vertices,
                surface: Surface::Cloth,
                start: t.map(|v| a.middle()[v as usize]),
                end: t.map(|v| b.middle()[v as usize]),
                hard_m,
                activation_m,
            });
        }
        contact::certify_scene(&faces, true)
    }

    /// At most one accepted linear endpoint-to-endpoint substep of the
    /// prescribed sequence. A negative duration replays backward; it is
    /// checked afresh, not an unchecked snapshot restore. No nonlinear
    /// between-frame animation or dynamic mechanical trajectory is certified.
    pub fn advance(&mut self, dt_sec: f32) -> Result<ReplayOutcome, String> {
        if !dt_sec.is_finite()
            || dt_sec == 0.
            || dt_sec.abs() > MAX_STEP_SEC
            || !(0.0..=SEQUENCE_DURATION_SEC).contains(&(self.current.time_sec + dt_sec))
        {
            return Err("invalid prescribed replay substep".into());
        }
        let mut dt = dt_sec;
        let mut attempts = Vec::new();
        for _ in 0..MAX_ATTEMPTS {
            let target = self.current.time_sec + dt;
            if target == self.current.time_sec {
                break;
            }
            let checked = self.trial(target).and_then(|trial| {
                let faces = self.proxy.source_sweep(
                    &self.template,
                    &self.current.body,
                    &trial.body,
                    Some(&self.current.palette),
                    &trial.palette,
                    self.layer.policy.air_m,
                )?;
                let report = self.certify(
                    faces,
                    &self.current.geometry.envelope,
                    &trial.geometry.envelope,
                );
                Ok((trial, report))
            });
            match checked {
                Ok((trial, report)) => {
                    let mut verdict = report.verdict;
                    let mut refusal = None;
                    if verdict == Verdict::CertifiedClear
                        && !initial_resample::independent_static(
                            &trial.geometry.envelope,
                            &trial.body,
                        )
                    {
                        verdict = Verdict::Unknown;
                        refusal = Some(
                            "independent original body/nonincident cloth endpoint margin".into(),
                        );
                    }
                    attempts.push(ReplayAttempt {
                        target_sec: target,
                        verdict,
                        refusal,
                        report: Some(report),
                    });
                    if verdict == Verdict::CertifiedClear {
                        let advanced_sec = target - self.current.time_sec;
                        self.current = trial;
                        return Ok(ReplayOutcome {
                            advanced_sec,
                            attempts,
                        });
                    }
                }
                Err(reason) => attempts.push(ReplayAttempt {
                    target_sec: target,
                    verdict: Verdict::Unknown,
                    refusal: Some(reason),
                    report: None,
                }),
            }
            dt *= 0.5;
        }
        Ok(ReplayOutcome {
            advanced_sec: 0.,
            attempts,
        })
    }
}

pub mod kinematic_targets;

pub mod inertial_shell;

impl crate::reference_shell::PeriodicSourceShell {
    /// Only accept the immutable, certified neutral replay topology and its
    /// source material receipt. Never use the current moving frame as rest.
    pub fn from_replay(
        replay: &FrozenRimReplay,
        material: crate::reference_shell::ShellMaterial,
    ) -> Result<Self, crate::reference_shell::PeriodicShellError> {
        let ledger = replay
            .nominal_material_reference()
            .map_err(crate::reference_shell::PeriodicShellError::SourceReceipt)?;
        let frozen = replay.frozen();
        Self::from_material_ledger(
            ledger,
            replay.source_identity(),
            &frozen.retained_ids,
            frozen.envelope.faces(),
            frozen.envelope.middle(),
            material,
        )
    }
}
