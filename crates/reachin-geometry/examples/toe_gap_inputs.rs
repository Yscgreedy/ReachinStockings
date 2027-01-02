//! Freeze neutral and optional posed toe geometry for the read-only #118 metrology tools.
//! The OBJ files are QA snapshots of the generator, not engineering exports.
use glam::{Mat4, Vec3};
use reachin_body::{BodySource, SkinPalette, evaluate_pose, skeleton::bones};
use reachin_core::{BuiltinMannequin, CutType, PoseParams, PosePreset, Recipe};
use reachin_geometry::{
    GeneratedMesh,
    foot_frame::{
        FootObservation, LocalFootFrame, NeutralBodyFrame, diagnose_neutral_feet,
    },
    generate_stocking_assets_for_body,
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

const NEUTRAL_BODY_FRAME: NeutralBodyFrame = NeutralBodyFrame {
    sagittal_origin_m: [0.0; 3],
    up: [0.0, 1.0, 0.0],
    toward_left: [1.0, 0.0, 0.0],
};

/// Generous outward capture margin (metres) so baseline clearance and +15 mm
/// inflated controls stay inside foot-local subregions without crossing sides.
const LOCAL_OUTWARD_PAD_M: f64 = 0.030;
const LOCAL_LATERAL_PAD_M: f64 = 0.025;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PoseSpec {
    Neutral,
    APose,
    Seated,
    SeatedCrossed,
    HighHeel,
}

impl PoseSpec {
    const ALL: [Self; 5] = [
        Self::Neutral,
        Self::APose,
        Self::Seated,
        Self::SeatedCrossed,
        Self::HighHeel,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::APose => "a_pose",
            Self::Seated => "seated",
            Self::SeatedCrossed => "seated_crossed",
            Self::HighHeel => "high_heel",
        }
    }

    fn manifest_pose_label(self) -> &'static str {
        match self {
            Self::Neutral => "neutral_unskinned",
            Self::APose => "a_pose",
            Self::Seated => "seated",
            Self::SeatedCrossed => "seated_crossed",
            Self::HighHeel => "high_heel",
        }
    }

    fn preset(self) -> Option<PosePreset> {
        match self {
            Self::Neutral => None,
            Self::APose => Some(PosePreset::APose),
            Self::Seated => Some(PosePreset::Seated),
            Self::SeatedCrossed => Some(PosePreset::SeatedCrossed),
            Self::HighHeel => Some(PosePreset::HighHeel),
        }
    }

    fn parse(token: &str) -> Result<Self, String> {
        match token {
            "neutral" => Ok(Self::Neutral),
            "a_pose" => Ok(Self::APose),
            "seated" => Ok(Self::Seated),
            "seated_crossed" => Ok(Self::SeatedCrossed),
            "high_heel" => Ok(Self::HighHeel),
            _ => Err(format!(
                "unknown pose '{token}'; expected neutral, a_pose, seated, seated_crossed, high_heel, or all"
            )),
        }
    }
}

struct CliOptions {
    output_dir: PathBuf,
    contact: bool,
    schema_v2: bool,
    poses: Option<Vec<PoseSpec>>,
}

#[derive(Clone, Copy)]
struct TransformedFrame {
    origin: [f64; 3],
    lateral: [f64; 3],
    up: [f64; 3],
    forward: [f64; 3],
    joint_name: &'static str,
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn normalize3(a: [f64; 3]) -> Result<[f64; 3], String> {
    let len = dot3(a, a).sqrt();
    if !len.is_finite() || len <= 1e-9 {
        return Err("degenerate foot frame axis after pose transform".into());
    }
    Ok(scale3(a, 1.0 / len))
}

fn transform_point(m: Mat4, p: [f64; 3]) -> Result<[f64; 3], String> {
    let q = m.transform_point3(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
    let out = [f64::from(q.x), f64::from(q.y), f64::from(q.z)];
    if !out.iter().all(|v| v.is_finite()) {
        return Err("non-finite transformed foot frame origin".into());
    }
    Ok(out)
}

fn transform_vector(m: Mat4, v: [f64; 3]) -> [f64; 3] {
    let q = m.transform_vector3(Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32));
    [f64::from(q.x), f64::from(q.y), f64::from(q.z)]
}

fn transform_foot_frame(
    frame: &LocalFootFrame,
    palette: Option<&SkinPalette>,
    is_left: bool,
) -> Result<TransformedFrame, String> {
    let (mat, joint_name) = match palette {
        None => (Mat4::IDENTITY, "none"),
        Some(pal) => {
            // BALL_* matches FOOT_* rigidly when ball local rotation is identity
            // (a_pose, seated, seated_crossed) and tracks counter-rotated toes in high_heel.
            let (idx, name) = if is_left {
                (bones::BALL_L, "ball_l")
            } else {
                (bones::BALL_R, "ball_r")
            };
            (Mat4::from_cols_array_2d(&pal.matrices[idx]), name)
        }
    };
    let origin = transform_point(mat, frame.ankle_band_center_m)?;
    let forward = normalize3(transform_vector(mat, frame.forward))?;
    let up_raw = transform_vector(mat, frame.up);
    let up = normalize3(sub3(up_raw, scale3(forward, dot3(up_raw, forward))))?;
    let lat_raw = transform_vector(mat, frame.lateral);
    let lat_orth = sub3(
        sub3(lat_raw, scale3(forward, dot3(lat_raw, forward))),
        scale3(up, dot3(lat_raw, up)),
    );
    let lateral = normalize3(lat_orth)?;
    Ok(TransformedFrame {
        origin,
        lateral,
        up,
        forward,
        joint_name,
    })
}

fn skin_mesh(mesh: &GeneratedMesh, palette: &SkinPalette) -> Result<GeneratedMesh, String> {
    let mats: [Mat4; 16] = std::array::from_fn(|i| Mat4::from_cols_array_2d(&palette.matrices[i]));
    let mut out = mesh.clone();
    for v in &mut out.vertices {
        let p = Vec3::from_array(v.position);
        let mut sum = 0.0_f32;
        let mut q = Vec3::ZERO;
        for k in 0..4 {
            let w = v.weights[k];
            if !w.is_finite() || w < 0.0 {
                return Err("non-finite or negative skin weight".into());
            }
            if w > 0.0 {
                let j = usize::from(v.joints[k]);
                if j >= mats.len() {
                    return Err(format!("joint index {j} out of palette bounds"));
                }
                q += mats[j].transform_point3(p) * w;
                sum += w;
            }
        }
        if sum <= 1e-6 {
            return Err("missing skin weights on vertex".into());
        }
        let pos = q / sum;
        if !pos.is_finite() {
            return Err("non-finite posed vertex position".into());
        }
        v.position = pos.to_array();
    }
    Ok(out)
}

fn dump(path: &Path, mesh: &GeneratedMesh) -> io::Result<()> {
    let mut out = BufWriter::new(fs::File::create_new(path)?);
    for vertex in &mesh.vertices {
        let [x, y, z] = vertex.position.map(f64::from);
        // Preserve original f32 coordinates in a f64 parser.
        writeln!(out, "v {x} {y} {z}")?;
    }
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        writeln!(out, "f {} {} {}", a + 1, b + 1, c + 1)?;
    }
    out.flush()
}

fn neutral_legacy_band_bounds(
    neutral_body: &GeneratedMesh,
    id: &str,
    label: &str,
    side: f32,
) -> Result<([f64; 3], [f64; 3]), String> {
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for v in &neutral_body.vertices {
        min_y = min_y.min(v.position[1]);
        max_y = max_y.max(v.position[1]);
    }
    let height = max_y - min_y;
    let (mut z_heel, mut z_toe) = (f32::INFINITY, f32::NEG_INFINITY);
    for v in &neutral_body.vertices {
        let [x, y, z] = v.position;
        if side * x > 0.005 && y < min_y + 0.10 * height {
            z_heel = z_heel.min(z);
            z_toe = z_toe.max(z);
        }
    }
    if z_toe - z_heel < 0.12 || !z_toe.is_finite() || !z_heel.is_finite() {
        return Err(format!("{id}/{label}: no usable global-axis foot band"));
    }
    let z_floor = f64::from(z_heel + 0.66 * (z_toe - z_heel) + 0.001);
    let y_ceiling = f64::from(min_y + 0.11 * height);
    let side_limit = f64::from(0.005f32);
    let (x0, x1) = if side > 0.0 {
        (side_limit, 3.0)
    } else {
        (-3.0, -side_limit)
    };
    Ok(([x0, -3.0, z_floor], [x1, y_ceiling, 3.0]))
}

fn write_schema_v1_regions(
    path: &Path,
    id: &str,
    source_obj: &str,
    pose: PoseSpec,
    neutral_body: &GeneratedMesh,
    posed_body: &GeneratedMesh,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut out = BufWriter::new(fs::File::create_new(path)?);
    let pose_label = pose.manifest_pose_label();
    writeln!(
        out,
        "{{\"schema\":1,\"units\":\"m\",\"fixture\":\"{id}\",\"source_obj\":\"{source_obj}\",\"pose\":\"{pose_label}\",\"regions\":["
    )?;
    let sides = [("left_forefoot", 1.0f32), ("right_forefoot", -1.0)];
    for (i, (label, side)) in sides.into_iter().enumerate() {
        let (lo, hi) = if matches!(pose, PoseSpec::Neutral | PoseSpec::APose) {
            neutral_legacy_band_bounds(neutral_body, id, label, side)?
        } else {
            // For posed schema-1 fallback, wrap the posed positions of vertices that
            // fell inside the neutral legacy forefoot band with a 30 mm capture margin.
            let (n_lo, n_hi) = neutral_legacy_band_bounds(neutral_body, id, label, side)?;
            let mut p_min = [f64::INFINITY; 3];
            let mut p_max = [f64::NEG_INFINITY; 3];
            for (nv, pv) in neutral_body.vertices.iter().zip(&posed_body.vertices) {
                let np = nv.position.map(f64::from);
                if (0..3).all(|k| np[k] > n_lo[k] && np[k] < n_hi[k]) {
                    let pp = pv.position.map(f64::from);
                    for k in 0..3 {
                        p_min[k] = p_min[k].min(pp[k]);
                        p_max[k] = p_max[k].max(pp[k]);
                    }
                }
            }
            if !p_min.iter().all(|v| v.is_finite()) {
                return Err(format!("{id}/{label}: empty posed legacy forefoot band").into());
            }
            (
                [p_min[0] - 0.03, p_min[1] - 0.03, p_min[2] - 0.03],
                [p_max[0] + 0.03, p_max[1] + 0.03, p_max[2] + 0.03],
            )
        };
        let comma = if i == 0 { "," } else { "" };
        if matches!(pose, PoseSpec::Neutral | PoseSpec::APose) {
            writeln!(
                out,
                "{{\"name\":\"{label}\",\"min\":[{},-3,{}],\"max\":[{},{},3]}}{comma}",
                lo[0], lo[2], hi[0], hi[1]
            )?;
        } else {
            writeln!(
                out,
                "{{\"name\":\"{label}\",\"min\":[{},{},{}],\"max\":[{},{},{}]}}{comma}",
                lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
            )?;
        }
    }
    writeln!(out, "]}}")?;
    out.flush()?;
    Ok(())
}

fn local_foot_extents(
    neutral_body: &GeneratedMesh,
    frame: &LocalFootFrame,
    side_sign: f64,
    min_y: f64,
    height: f64,
) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let low_y = min_y + 0.11 * height;
    for v in &neutral_body.vertices {
        let p = v.position.map(f64::from);
        if p[0] * side_sign > 0.003 && p[1] < low_y {
            let loc = frame.local_coordinates_m(p);
            for k in 0..3 {
                lo[k] = lo[k].min(loc[k]);
                hi[k] = hi[k].max(loc[k]);
            }
        }
    }
    (lo, hi)
}

fn append_unsupported_subregions(
    regions: &mut Vec<Value>,
    side_name: &str,
    fallback_reason: &str,
) {
    const SPECS: [(&str, &str, bool); 7] = [
        ("cut_ring", "cut_ring", false),
        ("toe_peak", "contact_expected", false),
        ("toe_dorsal", "contact_expected", false),
        ("toe_plantar", "contact_expected", false),
        ("toe_medial_margin", "contact_expected", false),
        ("toe_lateral_margin", "contact_expected", false),
        ("inter_toe_span", "span_suspension_allowed", true),
    ];
    for (subregion, role, span_allowed) in SPECS {
        regions.push(json!({
            "name": format!("{side_name}_{subregion}"),
            "kind": "unsupported",
            "frame": side_name,
            "side": side_name,
            "subregion": subregion,
            "subregion_role": role,
            "span_suspension_allowed": span_allowed,
            "unsupported_reason": fallback_reason,
        }));
    }
}

#[allow(clippy::too_many_arguments)]
fn build_side_schema_v2(
    id: &str,
    side_name: &str,
    is_left: bool,
    pose: PoseSpec,
    palette: Option<&SkinPalette>,
    neutral_body: &GeneratedMesh,
    obs: &FootObservation,
    min_y: f64,
    height: f64,
    frames_obj: &mut serde_json::Map<String, Value>,
    regions: &mut Vec<Value>,
    dorsal_probes: &mut Vec<Value>,
    section_planes: &mut serde_json::Map<String, Value>,
) -> Result<(), String> {
    let side_sign = if is_left { 1.0 } else { -1.0 };
    let legacy_label = format!("{side_name}_forefoot");
    let fallback_str = obs.fallback.map(|f| format!("{f:?}"));

    if let Some(frame) = &obs.frame {
        let tf = transform_foot_frame(frame, palette, is_left)?;
        let (foot_lo, foot_hi) = local_foot_extents(neutral_body, frame, side_sign, min_y, height);
        let mut peaks_local: Vec<[f64; 3]> = obs
            .distal_peak_candidates
            .iter()
            .map(|p| frame.local_coordinates_m(p.surface_witness_m))
            .collect();
        peaks_local.sort_by(|a, b| a[0].total_cmp(&b[0]));

        let cut_s = obs
            .transition_candidate
            .as_ref()
            .map(|t| t.candidate_section.s_m);
        let transition_interval = obs.transition_candidate.as_ref().map(|t| t.s_interval_m);
        let forefoot_s = obs.forefoot_section.as_ref().map(|s| s.s_m);

        frames_obj.insert(
            side_name.to_string(),
            json!({
                "side": side_name,
                "origin_m": tf.origin,
                "lateral": tf.lateral,
                "up": tf.up,
                "forward": tf.forward,
                "heel_s_m": frame.heel_s_m,
                "toe_s_m": frame.toe_s_m,
                "forefoot_section_s_m": forefoot_s,
                "transition_s_interval_m": transition_interval,
                "cut_s_m": cut_s,
                "pose_transform_joint": tf.joint_name,
                "confidence": obs.confidence,
                "unsupported_fallback": fallback_str,
                "distal_peaks_local_m": peaks_local,
                "foot_local_bounds_m": [
                    foot_lo[0], foot_lo[1], frame.heel_s_m,
                    foot_hi[0], foot_hi[1], frame.toe_s_m,
                ],
            }),
        );

        // Preserve legacy left_forefoot / right_forefoot band.
        if matches!(pose, PoseSpec::Neutral | PoseSpec::APose) {
            let (lo, hi) = neutral_legacy_band_bounds(
                neutral_body,
                id,
                &legacy_label,
                side_sign as f32,
            )?;
            regions.push(json!({
                "name": legacy_label,
                "kind": "world_aabb",
                "side": side_name,
                "subregion": "forefoot_legacy",
                "subregion_role": "legacy_band",
                "span_suspension_allowed": false,
                "unsupported_reason": Value::Null,
                "min": lo,
                "max": hi,
            }));
        } else {
            let length = frame.toe_s_m - frame.heel_s_m;
            let s_legacy = frame.heel_s_m + 0.66 * length + 0.001;
            regions.push(json!({
                "name": legacy_label,
                "kind": "local_box",
                "frame": side_name,
                "selection_rule": "all_vertices",
                "side": side_name,
                "subregion": "forefoot_legacy",
                "subregion_role": "legacy_band",
                "span_suspension_allowed": false,
                "unsupported_reason": Value::Null,
                "local_min": [foot_lo[0] - 0.04, foot_lo[1] - 0.04, s_legacy],
                "local_max": [foot_hi[0] + 0.04, foot_hi[1] + 0.02, frame.toe_s_m + 0.05],
                "normal_sector": Value::Null,
            }));
        }

        // Default cross-section planes (even for Generic where partial LocalFootFrame exists).
        let length = frame.toe_s_m - frame.heel_s_m;
        let mid_u = 0.5 * (foot_lo[0] + foot_hi[0]);
        let s_primary = cut_s
            .or(forefoot_s)
            .unwrap_or(frame.heel_s_m + 0.70 * length);
        let s_distal = match transition_interval {
            Some([_, s_split]) => 0.5 * (s_split + frame.toe_s_m),
            None => frame.heel_s_m + 0.85 * length,
        };
        let u_sagittal = peaks_local.first().map_or(mid_u, |p| p[0]);
        section_planes.insert(
            side_name.to_string(),
            json!({
                "transverse_cut_s_m": s_primary,
                "transverse_distal_s_m": s_distal,
                "sagittal_u_m": u_sagittal,
            }),
        );

        // Emit oriented subregions ONLY when #117A reports supported bilateral evidence.
        // Never fabricate anatomical subregions for Generic or any fallback foot.
        let Some(transition) = &obs.transition_candidate else {
            let reason = fallback_str
                .as_deref()
                .unwrap_or("UnsupportedDistalTransition");
            append_unsupported_subregions(regions, side_name, reason);
            return Ok(());
        };
        if obs.fallback.is_some() || peaks_local.len() < 2 {
            let reason = fallback_str.as_deref().unwrap_or("UnresolvedDistalPeaks");
            append_unsupported_subregions(regions, side_name, reason);
            return Ok(());
        }

        let s_cut = transition.candidate_section.s_m;
        let s_split = transition.s_interval_m[1];
        let mut cut_u = (f64::INFINITY, f64::NEG_INFINITY);
        let mut cut_v = (f64::INFINITY, f64::NEG_INFINITY);
        for &p in &transition.candidate_section.ring_m {
            let loc = frame.local_coordinates_m(p);
            cut_u.0 = cut_u.0.min(loc[0]);
            cut_u.1 = cut_u.1.max(loc[0]);
            cut_v.0 = cut_v.0.min(loc[1]);
            cut_v.1 = cut_v.1.max(loc[1]);
        }

        let mut toe_u = cut_u;
        let mut toe_v = cut_v;
        for v in &neutral_body.vertices {
            let p = v.position.map(f64::from);
            if p[0] * side_sign <= 0.003 {
                continue;
            }
            let loc = frame.local_coordinates_m(p);
            if loc[2] >= s_cut - 0.005
                && loc[0] >= cut_u.0 - 0.03
                && loc[0] <= cut_u.1 + 0.03
                && loc[1] <= cut_v.1 + 0.03
            {
                toe_u.0 = toe_u.0.min(loc[0]);
                toe_u.1 = toe_u.1.max(loc[0]);
                toe_v.0 = toe_v.0.min(loc[1]);
                toe_v.1 = toe_v.1.max(loc[1]);
            }
        }
        let u_mid = 0.5 * (toe_u.0 + toe_u.1);
        let v_mid = 0.5 * (toe_v.0 + toe_v.1);
        let v_h = (toe_v.1 - toe_v.0).max(0.01);
        let cut_half = ((s_split - s_cut) * 0.5 + 0.006).max(0.009);

        let local_subregion = |sub: &str,
                               role: &str,
                               lo: [f64; 3],
                               hi: [f64; 3],
                               sector: Option<([f64; 3], f64)>| {
            let sector_val = sector.map_or(Value::Null, |(axis, min_dot)| {
                json!({"axis": axis, "min_dot": min_dot})
            });
            json!({
                "name": format!("{side_name}_{sub}"),
                "kind": "local_box",
                "frame": side_name,
                "selection_rule": "centroid",
                "side": side_name,
                "subregion": sub,
                "subregion_role": role,
                "span_suspension_allowed": false,
                "unsupported_reason": Value::Null,
                "local_min": lo,
                "local_max": hi,
                "normal_sector": sector_val,
            })
        };

        regions.push(local_subregion(
            "cut_ring",
            "cut_ring",
            [
                cut_u.0 - LOCAL_LATERAL_PAD_M,
                cut_v.0 - LOCAL_OUTWARD_PAD_M,
                s_cut - cut_half,
            ],
            [
                cut_u.1 + LOCAL_LATERAL_PAD_M,
                cut_v.1 + LOCAL_OUTWARD_PAD_M,
                s_cut + cut_half,
            ],
            None,
        ));
        regions.push(local_subregion(
            "toe_peak",
            "contact_expected",
            [
                toe_u.0 - LOCAL_LATERAL_PAD_M,
                toe_v.0 - LOCAL_OUTWARD_PAD_M,
                s_split,
            ],
            [
                toe_u.1 + LOCAL_LATERAL_PAD_M,
                toe_v.1 + LOCAL_OUTWARD_PAD_M,
                frame.toe_s_m + LOCAL_OUTWARD_PAD_M,
            ],
            Some(([0.0, 0.0, 1.0], 0.45)),
        ));
        regions.push(local_subregion(
            "toe_dorsal",
            "contact_expected",
            [
                toe_u.0 - LOCAL_LATERAL_PAD_M,
                v_mid - 0.15 * v_h,
                s_cut,
            ],
            [
                toe_u.1 + LOCAL_LATERAL_PAD_M,
                toe_v.1 + LOCAL_OUTWARD_PAD_M,
                frame.toe_s_m + LOCAL_OUTWARD_PAD_M,
            ],
            Some(([0.0, 1.0, 0.0], 0.45)),
        ));
        regions.push(local_subregion(
            "toe_plantar",
            "contact_expected",
            [
                toe_u.0 - LOCAL_LATERAL_PAD_M,
                toe_v.0 - LOCAL_OUTWARD_PAD_M,
                s_cut,
            ],
            [
                toe_u.1 + LOCAL_LATERAL_PAD_M,
                v_mid + 0.15 * v_h,
                frame.toe_s_m + LOCAL_OUTWARD_PAD_M,
            ],
            Some(([0.0, -1.0, 0.0], 0.45)),
        ));
        regions.push(local_subregion(
            "toe_medial_margin",
            "contact_expected",
            [
                toe_u.0 - LOCAL_LATERAL_PAD_M,
                toe_v.0 - LOCAL_OUTWARD_PAD_M,
                s_cut,
            ],
            [
                u_mid,
                toe_v.1 + LOCAL_OUTWARD_PAD_M,
                frame.toe_s_m + LOCAL_OUTWARD_PAD_M,
            ],
            Some(([-1.0, 0.0, 0.0], 0.45)),
        ));
        regions.push(local_subregion(
            "toe_lateral_margin",
            "contact_expected",
            [
                u_mid,
                toe_v.0 - LOCAL_OUTWARD_PAD_M,
                s_cut,
            ],
            [
                toe_u.1 + LOCAL_LATERAL_PAD_M,
                toe_v.1 + LOCAL_OUTWARD_PAD_M,
                frame.toe_s_m + LOCAL_OUTWARD_PAD_M,
            ],
            Some(([1.0, 0.0, 0.0], 0.45)),
        ));

        let mut span_boxes = Vec::new();
        let mut span_chords = Vec::new();
        for (idx, pair) in peaks_local.windows(2).enumerate() {
            let (pa, pb) = (pair[0], pair[1]);
            let du = pb[0] - pa[0];
            if du <= 0.004 {
                continue;
            }
            let u0 = pa[0] + 0.18 * du;
            let u1 = pb[0] - 0.18 * du;
            let s_hi = pa[2].max(pb[2]) + LOCAL_OUTWARD_PAD_M;
            span_boxes.push(json!({
                "min": [u0, toe_v.0 - LOCAL_OUTWARD_PAD_M, s_split],
                "max": [u1, toe_v.1 + LOCAL_OUTWARD_PAD_M, s_hi],
            }));
            span_chords.push(json!([pa, pb]));
            dorsal_probes.push(json!({
                "name": format!("{side_name}_inter_toe_chord_{idx}"),
                "frame": side_name,
                "local_lateral_m": 0.5 * (pa[0] + pb[0]),
                "local_forward_m": 0.5 * (pa[2] + pb[2]),
            }));
        }
        if span_boxes.is_empty() {
            regions.push(json!({
                "name": format!("{side_name}_inter_toe_span"),
                "kind": "unsupported",
                "frame": side_name,
                "side": side_name,
                "subregion": "inter_toe_span",
                "subregion_role": "span_suspension_allowed",
                "span_suspension_allowed": true,
                "unsupported_reason": "UnresolvedInterToeSpan",
            }));
        } else {
            regions.push(json!({
                "name": format!("{side_name}_inter_toe_span"),
                "kind": "local_box",
                "frame": side_name,
                "selection_rule": "centroid",
                "side": side_name,
                "subregion": "inter_toe_span",
                "subregion_role": "span_suspension_allowed",
                "span_suspension_allowed": true,
                "span_suspension_rationale": "Knit bridge spans adjacent distal toe peaks without collapsing into the inter-toe cleft; geometric separation over the cleft is expected, not a fit defect.",
                "span_bridge_chords_local_m": span_chords,
                "unsupported_reason": Value::Null,
                "local_boxes": span_boxes,
                "normal_sector": Value::Null,
            }));
        }
    } else {
        let reason = fallback_str.as_deref().unwrap_or("MissingSide");
        frames_obj.insert(
            side_name.to_string(),
            json!({
                "side": side_name,
                "confidence": 0.0,
                "unsupported_fallback": reason,
            }),
        );
        let (lo, hi) =
            neutral_legacy_band_bounds(neutral_body, id, &legacy_label, side_sign as f32)?;
        regions.push(json!({
            "name": legacy_label,
            "kind": "world_aabb",
            "side": side_name,
            "subregion": "forefoot_legacy",
            "subregion_role": "legacy_band",
            "span_suspension_allowed": false,
            "unsupported_reason": Value::Null,
            "min": lo,
            "max": hi,
        }));
        append_unsupported_subregions(regions, side_name, reason);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_schema_v2_regions(
    path: &Path,
    id: &str,
    source_obj: &str,
    pose: PoseSpec,
    contact: bool,
    palette: Option<&SkinPalette>,
    neutral_body: &GeneratedMesh,
    feet: &reachin_geometry::foot_frame::FeetObservation,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in &neutral_body.vertices {
        let y = f64::from(v.position[1]);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let height = max_y - min_y;

    let mut frames_obj = serde_json::Map::new();
    let mut regions = Vec::new();
    let mut dorsal_probes = Vec::new();
    let mut section_planes = serde_json::Map::new();

    for (side_name, is_left, obs) in [("left", true, &feet.left), ("right", false, &feet.right)] {
        build_side_schema_v2(
            id,
            side_name,
            is_left,
            pose,
            palette,
            neutral_body,
            obs,
            min_y,
            height,
            &mut frames_obj,
            &mut regions,
            &mut dorsal_probes,
            &mut section_planes,
        )?;
    }

    let manifest = json!({
        "schema": 2,
        "units": "m",
        "fixture": id,
        "source_obj": source_obj,
        "pose": pose.manifest_pose_label(),
        "pose_preset": pose.id(),
        "contact_mode": if contact { "toe_contact" } else { "baseline" },
        "frames": frames_obj,
        "regions": regions,
        "dorsal_probes": dorsal_probes,
        "section_planes": section_planes,
    });
    let mut out = BufWriter::new(fs::File::create_new(path)?);
    serde_json::to_writer_pretty(&mut out, &manifest)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

fn suite(opts: &CliOptions) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir(&opts.output_dir)?;
    let body_specs = [
        (
            "standard",
            BuiltinMannequin::Cc0FemaleStandard,
            "cc0_female_lower.obj",
        ),
        (
            "generic",
            BuiltinMannequin::Cc0FemaleGeneric,
            "cc0_female_generic_lower.obj",
        ),
        (
            "athletic",
            BuiltinMannequin::Cc0FemaleAthletic,
            "cc0_female_athletic_lower.obj",
        ),
    ];

    for (id, mannequin, source_obj) in body_specs {
        let body_dir = opts.output_dir.join(id);
        fs::create_dir(&body_dir)?;
        let body = BodySource::Bundled(mannequin).load()?;
        let mut base_recipe = Recipe::default();
        base_recipe.pose.mannequin = mannequin;
        base_recipe.silhouette.cut_type = CutType::Pantyhose;
        base_recipe.silhouette.open_toe = false;
        base_recipe.silhouette.s_end = 0.90;
        base_recipe.silhouette.thigh_squish = 0.0;
        let (assets, contact_report) = if opts.contact {
            let (assets, report) =
                reachin_geometry::toe_contact::generate_with_toe_contact(&base_recipe, body.as_ref());
            eprintln!("{id}: {report:?}");
            (assets, Some(format!("{report:#?}")))
        } else {
            (generate_stocking_assets_for_body(&base_recipe, body.as_ref()), None)
        };

        let feet = if opts.schema_v2 {
            let positions: Vec<[f64; 3]> = assets
                .body_preview
                .vertices
                .iter()
                .map(|v| v.position.map(f64::from))
                .collect();
            let (triangles, leftover) = assets.body_preview.indices.as_chunks::<3>();
            if !leftover.is_empty() {
                return Err(format!("{id}: non-triangular body preview index list").into());
            }
            Some(
                diagnose_neutral_feet(&positions, triangles, NEUTRAL_BODY_FRAME)
                    .map_err(|e| format!("{id}: foot_frame diagnostic error: {e:?}"))?,
            )
        } else {
            None
        };

        if let Some(ref poses) = opts.poses {
            if let Some(ref txt) = contact_report {
                fs::write(body_dir.join("toe-contact.txt"), txt)?;
            }
            for &pose in poses {
                let pose_dir = body_dir.join(pose.id());
                fs::create_dir(&pose_dir)?;
                let mut pose_recipe = base_recipe.clone();
                let palette = if let Some(preset) = pose.preset() {
                    pose_recipe.pose.preset = preset;
                    pose_recipe.pose.hip_shift = 0.0;
                    pose_recipe.pose.knee_bend = 0.0;
                    pose_recipe.pose.heel_arch = 0.0;
                    pose_recipe.pose.animate_walk = false;
                    let params = PoseParams {
                        mannequin,
                        preset,
                        hip_shift: 0.0,
                        knee_bend: 0.0,
                        heel_arch: 0.0,
                        animate_walk: false,
                        ..PoseParams::default()
                    };
                    Some(evaluate_pose(body.skeleton(), &params, 0.0))
                } else {
                    None
                };

                let posed_body = match &palette {
                    Some(pal) => skin_mesh(&assets.body_preview, pal)?,
                    None => assets.body_preview.clone(),
                };
                dump(&pose_dir.join("body.obj"), &posed_body)?;
                for (lod, sock) in [&assets.lod0, &assets.lod1, &assets.lod2]
                    .into_iter()
                    .enumerate()
                {
                    let posed_sock = match &palette {
                        Some(pal) => skin_mesh(sock, pal)?,
                        None => sock.clone(),
                    };
                    dump(&pose_dir.join(format!("stocking-lod{lod}.obj")), &posed_sock)?;
                }
                fs::write(
                    pose_dir.join("recipe.rsk.json"),
                    pose_recipe.to_json_pretty()?,
                )?;
                if let Some(ref txt) = contact_report {
                    fs::write(pose_dir.join("toe-contact.txt"), txt)?;
                }
                if let Some(ref obs) = feet {
                    write_schema_v2_regions(
                        &pose_dir.join("regions.json"),
                        id,
                        source_obj,
                        pose,
                        opts.contact,
                        palette.as_ref(),
                        &assets.body_preview,
                        obs,
                    )?;
                } else {
                    write_schema_v1_regions(
                        &pose_dir.join("regions.json"),
                        id,
                        source_obj,
                        pose,
                        &assets.body_preview,
                        &posed_body,
                    )?;
                }
            }
        } else {
            if let Some(ref txt) = contact_report {
                fs::write(body_dir.join("toe-contact.txt"), txt)?;
            }
            dump(&body_dir.join("body.obj"), &assets.body_preview)?;
            for (lod, sock) in [&assets.lod0, &assets.lod1, &assets.lod2]
                .into_iter()
                .enumerate()
            {
                dump(&body_dir.join(format!("stocking-lod{lod}.obj")), sock)?;
            }
            fs::write(
                body_dir.join("recipe.rsk.json"),
                base_recipe.to_json_pretty()?,
            )?;
            if let Some(ref obs) = feet {
                write_schema_v2_regions(
                    &body_dir.join("regions.json"),
                    id,
                    source_obj,
                    PoseSpec::Neutral,
                    opts.contact,
                    None,
                    &assets.body_preview,
                    obs,
                )?;
            } else {
                write_schema_v1_regions(
                    &body_dir.join("regions.json"),
                    id,
                    source_obj,
                    PoseSpec::Neutral,
                    &assets.body_preview,
                    &assets.body_preview,
                )?;
            }
        }
    }

    if let Some(ref poses) = opts.poses {
        let suite_manifest = json!({
            "schema": if opts.schema_v2 { 2 } else { 1 },
            "layout": "body_pose_nested",
            "contact_mode": if opts.contact { "toe_contact" } else { "baseline" },
            "bodies": ["standard", "generic", "athletic"],
            "lods": [0, 1, 2],
            "poses": poses.iter().map(|p| p.id()).collect::<Vec<_>>(),
        });
        let mut out = BufWriter::new(fs::File::create_new(
            opts.output_dir.join("suite-manifest.json"),
        )?);
        serde_json::to_writer_pretty(&mut out, &suite_manifest)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}

fn parse_poses(spec: &str) -> Result<Vec<PoseSpec>, String> {
    if spec == "all" {
        return Ok(PoseSpec::ALL.to_vec());
    }
    let mut poses = Vec::new();
    for raw in spec.split(',') {
        let token = raw.trim();
        if token.is_empty() {
            return Err("empty pose name in --poses list".into());
        }
        let pose = PoseSpec::parse(token)?;
        if poses.contains(&pose) {
            return Err(format!("duplicate pose '{token}' in --poses list"));
        }
        poses.push(pose);
    }
    if poses.is_empty() {
        return Err("--poses requires at least one pose".into());
    }
    Ok(poses)
}

fn parse_args() -> Result<CliOptions, String> {
    const USAGE: &str = "usage: toe_gap_inputs <new-output-directory> [--contact] [--schema-v2] [--poses <neutral|all|csv>]";
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return Err(USAGE.into());
    }
    let output_dir = PathBuf::from(&args[0]);
    if args[0].starts_with('-') {
        return Err(USAGE.into());
    }
    let mut contact = false;
    let mut schema_v2 = false;
    let mut poses: Option<Vec<PoseSpec>> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--contact" => {
                if contact {
                    return Err("duplicate --contact flag".into());
                }
                contact = true;
                i += 1;
            }
            "--schema-v2" => {
                if schema_v2 {
                    return Err("duplicate --schema-v2 flag".into());
                }
                schema_v2 = true;
                i += 1;
            }
            "--poses" => {
                if poses.is_some() {
                    return Err("duplicate --poses flag".into());
                }
                let Some(val) = args.get(i + 1) else {
                    return Err(USAGE.into());
                };
                poses = Some(parse_poses(val)?);
                i += 2;
            }
            _ => return Err(format!("unexpected argument '{}'\n{USAGE}", args[i])),
        }
    }
    Ok(CliOptions {
        output_dir,
        contact,
        schema_v2,
        poses,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opts = parse_args()?;
    suite(&opts)
}
