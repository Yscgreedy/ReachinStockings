use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, fs,
    path::Path,
    process::ExitCode,
};

use glam::DVec3;
use reachin_body::BodySource;
use reachin_core::{ExportFitBasis, GarmentClass, Recipe, SCHEMA_VERSION};
use reachin_geometry::{GeneratedMesh, generate_stocking_assets_for_body};
use serde_json::{Value, json};

const USAGE: &str = "Usage: cargo run --release -p reachin-export --example reference_surface -- template RECIPE.rsk.json | report RECIPE.rsk.json REFERENCE.json";
const COORDINATES: &str = "right_handed_y_up_metres";

struct Metric {
    j: f64,
    min_stretch: f64,
    max_stretch: f64,
    rest_area: f64,
    worn_area: f64,
}

fn metric(rest: [DVec3; 3], worn: [DVec3; 3]) -> Option<Metric> {
    let r1 = rest[1] - rest[0];
    let r2 = rest[2] - rest[0];
    let w1 = worn[1] - worn[0];
    let w2 = worn[2] - worn[0];
    let length = r1.length();
    let rest_twice = r1.cross(r2).length();
    let worn_twice = w1.cross(w2).length();
    if !rest_twice.is_finite()
        || !worn_twice.is_finite()
        || length <= 0.0
        || rest_twice <= 1e-12 * length * r2.length()
        || worn_twice <= 1e-12 * w1.length() * w2.length()
    {
        return None;
    }

    // Flatten each explicit reference triangle isometrically; its local axes
    // are geometric basis vectors, not inferred wale/course directions.
    let height = rest_twice / length;
    let u = w1 / length;
    let v = (w2 - u * (r1.dot(r2) / length)) / height;
    let a = u.length_squared();
    let b = v.length_squared();
    let c = u.dot(v);
    let max_stretch = (0.5 * (a + b + (a - b).hypot(2.0 * c))).sqrt();
    let j = worn_twice / rest_twice;
    let min_stretch = j / max_stretch;
    if ![j, min_stretch, max_stretch].iter().all(|x| x.is_finite() && *x > 0.0) {
        return None;
    }
    Some(Metric {
        j,
        min_stretch,
        max_stretch,
        rest_area: rest_twice / 2.0,
        worn_area: worn_twice / 2.0,
    })
}

fn load_mesh(path: &Path) -> Result<(GeneratedMesh, Value), String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Read recipe failed: {e}"))?;
    let mut recipe = Recipe::from_json(&raw).map_err(|e| format!("Invalid recipe: {e}"))?;
    if recipe.schema_version != SCHEMA_VERSION || recipe.garment_class != GarmentClass::Stocking {
        return Err("Expected a supported stocking recipe version".into());
    }
    recipe.sanitize();
    if recipe.export.fit_basis == ExportFitBasis::TargetNeutral {
        recipe.silhouette.thigh_squish = 0.0;
    }
    let source = BodySource::from_recipe(&recipe)?;
    let body = source.load()?;
    let mesh = generate_stocking_assets_for_body(&recipe, body.as_ref()).lod0;
    if mesh.indices.is_empty() {
        return Err("No garment triangles on the selected body".into());
    }
    // Integer bit patterns preserve exact correspondence across JSON roundtrips.
    // Never guess vertex matching by proximity or remap a different topology.
    let binding = json!({
        "mannequin": source.manifest_id(),
        "fit_basis": recipe.export.fit_basis,
        "vertex_position_bits": mesh.vertices.iter().map(|v| v.position.map(f32::to_bits)).collect::<Vec<_>>(),
        "vertex_uv_bits": mesh.vertices.iter().map(|v| v.uv.map(f32::to_bits)).collect::<Vec<_>>(),
        "triangle_indices": mesh.indices,
    });
    Ok((mesh, binding))
}

fn template(mesh: &GeneratedMesh, binding: &Value) -> Value {
    json!({
        "schema_version": 1,
        "coordinates": COORDINATES,
        "provenance": "unfilled",
        "binding": binding,
        "rest_positions_m": vec![Value::Null; mesh.vertices.len()],
        "face_domains": vec![Value::Null; mesh.indices.len() / 3],
        "arc_paths": [],
    })
}

fn positions(value: &Value, n: usize) -> Result<Vec<Option<DVec3>>, String> {
    let entries = value.as_array().filter(|a| a.len() == n)
        .ok_or("rest_positions_m must have one row per indexed vertex")?;
    entries.iter().enumerate().map(|(i, item)| {
        if item.is_null() {
            return Ok(None);
        }
        let a = item.as_array().filter(|a| a.len() == 3)
            .ok_or_else(|| format!("Invalid rest position at vertex {i}"))?;
        let xyz: [f64; 3] = std::array::from_fn(|k| a[k].as_f64().unwrap_or(f64::NAN));
        if !xyz.iter().all(|x| x.is_finite()) {
            return Err(format!("Nonfinite rest coordinate at vertex {i}"));
        }
        Ok(Some(DVec3::from_array(xyz)))
    }).collect()
}

fn domains(value: &Value, n: usize) -> Result<Vec<Option<&str>>, String> {
    let entries = value.as_array().filter(|a| a.len() == n)
        .ok_or("face_domains must have one row per indexed triangle")?;
    entries.iter().enumerate().map(|(i, item)| {
        if item.is_null() {
            return Ok(None);
        }
        item.as_str().filter(|s| !s.trim().is_empty() && s.len() <= 100)
            .map(Some).ok_or_else(|| format!("Invalid reference domain label at face {i}"))
    }).collect()
}

fn same_periodic_u(a: f32, b: f32) -> bool {
    let delta = (f64::from(a) - f64::from(b)).abs();
    let turns = delta.round();
    delta == 0.0 || (turns >= 1.0 && (delta - turns).abs() <= 1e-6)
}

fn validate_seam_copies(mesh: &GeneratedMesh, rest: &[Option<DVec3>]) -> Result<(), String> {
    let mut seen = HashMap::<_, Vec<(f32, DVec3, usize)>>::new();
    for (i, (vertex, position)) in mesh.vertices.iter().zip(rest).enumerate() {
        let Some(position) = position else { continue };
        let key = (vertex.position.map(f32::to_bits), vertex.uv[1].to_bits());
        let copies = seen.entry(key).or_default();
        // Compare exact positional/longitudinal copies, not rounded U buckets.
        // Adding one UV tile can cross a bucket boundary through f32 rounding.
        for &(u, previous, j) in copies.iter() {
            if same_periodic_u(vertex.uv[0], u) && previous.distance(*position) > 1e-6 {
                return Err(format!("Inconsistent explicit reference at seam copies {j}/{i}"));
            }
        }
        copies.push((vertex.uv[0], *position, i));
    }
    Ok(())
}

#[derive(Default)]
struct Coverage {
    faces: usize,
    missing_reference: usize,
    unspecified_domain: usize,
    degenerate: usize,
    worn_area: f64,
    valid_worn_area: f64,
    valid_rest_area: f64,
}

impl Coverage {
    fn record(&mut self, domain: Option<&str>, rest_available: bool, area: f64, m: Option<&Metric>) {
        self.faces += 1;
        self.worn_area += if area.is_finite() { area } else { 0.0 };
        if domain.is_none() {
            self.unspecified_domain += 1;
        } else if !rest_available {
            self.missing_reference += 1;
        } else if let Some(m) = m {
            self.valid_worn_area += m.worn_area;
            self.valid_rest_area += m.rest_area;
        } else {
            self.degenerate += 1;
        }
    }

    fn value(&self) -> Value {
        json!({
            "faces": self.faces,
            "valid_faces": self.faces - self.unspecified_domain - self.missing_reference - self.degenerate,
            "unspecified_domain_faces": self.unspecified_domain,
            "missing_reference_faces": self.missing_reference,
            "degenerate_metric_faces": self.degenerate,
            "worn_area_m2": self.worn_area,
            "valid_worn_area_m2": self.valid_worn_area,
            "valid_reference_area_m2": self.valid_rest_area,
            "valid_worn_area_fraction": (self.worn_area > 0.0).then(|| self.valid_worn_area / self.worn_area),
            "valid_worn_to_reference_area_ratio": (self.valid_rest_area > 0.0).then(|| self.valid_worn_area / self.valid_rest_area),
        })
    }
}

fn edge(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

fn arc_paths(value: &Value, mesh: &GeneratedMesh, rest: &[Option<DVec3>]) -> Result<Vec<Value>, String> {
    let paths = value.as_array().ok_or("arc_paths must be an array")?;
    let edges: HashSet<_> = mesh.indices.as_chunks::<3>().0.iter().flat_map(|t| {
        [edge(t[0] as usize, t[1] as usize), edge(t[1] as usize, t[2] as usize), edge(t[2] as usize, t[0] as usize)]
    }).collect();
    paths.iter().map(|path| {
        let label = path["label"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 100)
            .ok_or("Expected arc path label")?;
        let vertices = path["vertices"].as_array().filter(|a| a.len() >= 2)
            .ok_or("Expected at least two arc path vertex indices")?;
        let indices = vertices.iter().map(|v| {
            v.as_u64().and_then(|i| usize::try_from(i).ok()).filter(|&i| i < mesh.vertices.len())
                .ok_or("Invalid arc path vertex")
        }).collect::<Result<Vec<_>, _>>()?;
        let mut seen = HashSet::new();
        let mut lengths = (0.0, Some(0.0));
        for pair in indices.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a == b || !edges.contains(&edge(a, b)) || !seen.insert(edge(a, b)) {
                return Err(format!("Arc path {label} must follow distinct indexed mesh edges"));
            }
            let p = DVec3::from_array(mesh.vertices[a].position.map(f64::from));
            let q = DVec3::from_array(mesh.vertices[b].position.map(f64::from));
            lengths.0 += p.distance(q);
            lengths.1 = lengths.1.zip(rest[a]).zip(rest[b]).map(|((sum, r), s)| sum + r.distance(s));
        }
        let ratio = lengths.1.filter(|x| *x > 0.0 && x.is_finite()).map(|x| lengths.0 / x);
        Ok(json!({
            "label": label, "edge_count": indices.len() - 1,
            "worn_length_m": lengths.0, "reference_length_m": lengths.1.filter(|x| x.is_finite()),
            "length_ratio": ratio,
        }))
    }).collect()
}

fn report(mesh: &GeneratedMesh, binding: &Value, reference: &Value) -> Result<Value, String> {
    if reference["schema_version"] != 1 || reference["coordinates"] != COORDINATES {
        return Err("Unknown explicit reference surface version or coordinate convention".into());
    }
    let provenance = reference["provenance"].as_str()
        .filter(|s| matches!(*s, "synthetic_control" | "authored_unverified"))
        .ok_or("Declare synthetic_control or authored_unverified reference provenance")?;
    if &reference["binding"] != binding {
        return Err("Reference binding does not exactly match selected indexed garment".into());
    }
    let rest = positions(&reference["rest_positions_m"], mesh.vertices.len())?;
    let domains = domains(&reference["face_domains"], mesh.indices.len() / 3)?;
    validate_seam_copies(mesh, &rest)?;
    let paths = match reference.get("arc_paths") {
        Some(value) => arc_paths(value, mesh, &rest)?,
        None => Vec::new(),
    };
    let mut total = Coverage::default();
    let mut regions: BTreeMap<&str, Coverage> = BTreeMap::new();
    let faces = mesh.indices.as_chunks::<3>().0.iter().zip(domains).map(|(t, domain)| {
        let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
        let worn = [a, b, c].map(|i| DVec3::from_array(mesh.vertices[i].position.map(f64::from)));
        let area = (worn[1] - worn[0]).cross(worn[2] - worn[0]).length() / 2.0;
        let explicit = rest[a].zip(rest[b]).zip(rest[c]).map(|((a, b), c)| [a, b, c]);
        let m = domain.and(explicit).and_then(|reference| metric(reference, worn));
        total.record(domain, explicit.is_some(), area, m.as_ref());
        if let Some(domain) = domain {
            regions.entry(domain).or_default().record(Some(domain), explicit.is_some(), area, m.as_ref());
        }
        m.map(|m| json!({
            "domain": domain, "j": m.j,
            "min_principal_stretch": m.min_stretch, "max_principal_stretch": m.max_stretch,
        })).unwrap_or(Value::Null)
    }).collect::<Vec<_>>();
    Ok(json!({
        "schema_version": 1,
        "coordinates": COORDINATES,
        "provenance": provenance,
        "interpretation": "intrinsic_geometric_metric_not_verified_calibration_or_knit_directions",
        "orientation_flips_checked": false,
        "overall": total.value(),
        "domains": regions.into_iter().map(|(label, cov)| (label, cov.value())).collect::<BTreeMap<_, _>>(),
        "faces": faces,
        "arc_paths": paths,
    }))
}

fn run() -> Result<Value, String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 2 && args[0] == "template" {
        let (mesh, binding) = load_mesh(Path::new(&args[1]))?;
        Ok(template(&mesh, &binding))
    } else if args.len() == 3 && args[0] == "report" {
        let (mesh, binding) = load_mesh(Path::new(&args[1]))?;
        let raw = fs::read_to_string(&args[2]).map_err(|e| format!("Read reference failed: {e}"))?;
        let reference: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid reference: {e}"))?;
        report(&mesh, &binding, &reference)
    } else {
        Err(USAGE.into())
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).expect("JSON report"));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use reachin_geometry::GarmentVertex;

    fn mesh(positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
        GeneratedMesh {
            name: String::new(),
            vertices: positions.iter().map(|&position| GarmentVertex {
                position, ..GarmentVertex::zeroed()
            }).collect(),
            quads: vec![],
            indices: indices.to_vec(),
            squish_morph_deltas: vec![],
        }
    }

    #[test]
    fn tube_and_cap_have_correct_independent_material_metrics() {
        // Circumferential edges of a cylinder are chords; both the relaxed
        // and stretched discrete surfaces use the same chords. The side has
        // radial scale 2 and axial scale 1.5; the cap has two radial axes.
        let z = DVec3::new(0.0, 2.0, 0.0);
        let a = DVec3::X;
        let b = DVec3::Z;
        let side = [a, b, a + z];
        let cap = [DVec3::ZERO, a, b];
        let stretch = DVec3::new(2.0, 1.5, 2.0);
        let s = metric(side, side.map(|p| p * stretch)).unwrap();
        let c = metric(cap, cap.map(|p| p * stretch)).unwrap();
        for (m, expected) in [(s, [3., 1.5, 2.]), (c, [4., 2., 2.])] {
            for (actual, target) in [m.j, m.min_stretch, m.max_stretch].into_iter().zip(expected) {
                assert!((actual - target).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn rigid_motion_and_reflection_preserve_intrinsic_metric_but_degenerate_is_rejected() {
        let p = [DVec3::new(1., 2., 3.), DVec3::new(1., 2., 4.), DVec3::new(2., 3., 4.)];
        let m = metric(p, p.map(|p| DVec3::new(-p.y, p.x, -p.z) + DVec3::splat(5.0))).unwrap();
        assert!((m.j - 1.0).abs() < 1e-12);
        assert!((m.min_stretch - 1.).abs() < 1e-12);
        assert!((m.max_stretch - 1.).abs() < 1e-12);
        assert!(metric([p[0]; 3], p).is_none());
        assert!(metric(p, [p[1]; 3]).is_none());
        // Rigidly mirror a single axis: still identity metric, not proof of orientation.
        assert!((metric(p, p.map(|p| DVec3::new(-p.x, p.y, p.z))).unwrap().j - 1.).abs() < 1e-12);
    }

    #[test]
    fn separate_domains_share_topology_and_arc_but_unknown_and_mismatch_never_become_zero() {
        // Three connected surface patches, whose face labels may represent
        // two legs and a pelvis panel. UVs are all intentionally collapsed.
        let p = [[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[0.,0.,1.],[-1.,0.,0.]];
        let mesh = mesh(&p, &[0,1,2, 0,2,3, 0,3,4]);
        let binding = json!({"triangle_indices": mesh.indices});
        let mut surface = template(&mesh, &binding);
        assert!(report(&mesh, &binding, &surface).is_err());
        surface["provenance"] = json!("synthetic_control");
        surface["face_domains"] = json!(["leg_l", "pelvis", "leg_r"]);
        surface["rest_positions_m"] = json!(p.map(|p| p.map(|x| x / 2.)));
        surface["arc_paths"] = json!([{"label":"foot_to_leg","vertices":[1,0,2,3]}]);
        let r = report(&mesh, &binding, &surface).unwrap();
        assert_eq!(r["overall"]["valid_faces"], 3);
        assert_eq!(r["domains"]["pelvis"]["valid_faces"], 1);
        assert_eq!(r["faces"][0]["j"], 4.);
        assert_eq!(r["faces"][2]["min_principal_stretch"], 2.);
        assert_eq!(r["arc_paths"][0]["length_ratio"], 2.);
        surface["rest_positions_m"][4] = Value::Null;
        surface["face_domains"][0] = Value::Null;
        let r = report(&mesh, &binding, &surface).unwrap();
        assert_eq!(r["overall"]["valid_faces"], 1);
        assert_eq!(r["overall"]["missing_reference_faces"], 1);
        assert_eq!(r["overall"]["unspecified_domain_faces"], 1);
        assert!(r["faces"][0].is_null() && r["faces"][2].is_null());
        let wrong_binding = json!({"triangle_indices": [0,1,2, 0,2,3, 0,4,3]});
        assert!(report(&mesh, &wrong_binding, &surface).is_err());
        surface["arc_paths"] = json!([{"label":"invalid","vertices":[1,4]}]);
        assert!(report(&mesh, &binding, &surface).is_err());
        surface.as_object_mut().unwrap().remove("arc_paths");
        assert_eq!(report(&mesh, &binding, &surface).unwrap()["arc_paths"], json!([]));
        surface["arc_paths"] = Value::Null;
        assert!(report(&mesh, &binding, &surface).is_err());
    }

    #[test]
    fn mismatched_exact_seam_copies_are_rejected_without_remapping() {
        let mut mesh = mesh(&[[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[0.,0.,0.]], &[0,1,2]);
        mesh.vertices[3].uv = [1.0,0.0];
        let rest = [Some(DVec3::ZERO), Some(DVec3::X), Some(DVec3::Y), Some(DVec3::Z)];
        assert!(validate_seam_copies(&mesh, &rest).is_err());
        let mut valid = rest;
        valid[3] = valid[0];
        assert!(validate_seam_copies(&mesh, &valid).is_ok());
    }

    #[test]
    fn true_periodic_copies_across_rounding_boundary_are_checked_but_other_domains_are_not() {
        let mut mesh = mesh(&[[0.,0.,0.],[1.,0.,0.],[0.,1.,0.],[0.,0.,0.]], &[0,1,2]);
        // Actual athletic LOD0 periodic copies (373/450).
        mesh.vertices[0].uv = [0.009029477, 0.25];
        mesh.vertices[3].uv = [1.0090295, 0.25];
        let rest = [Some(DVec3::ZERO), Some(DVec3::X), Some(DVec3::Y), Some(DVec3::Z * 0.01)];
        assert!(validate_seam_copies(&mesh, &rest).is_err());
        let mut valid = rest;
        valid[3] = valid[0];
        assert!(validate_seam_copies(&mesh, &valid).is_ok());
        // Neither nearby nonperiodic U nor a different V is the same chart copy.
        mesh.vertices[3].uv = [mesh.vertices[0].uv[0] + 0.0000003, 0.25];
        assert!(validate_seam_copies(&mesh, &rest).is_ok());
        mesh.vertices[3].uv = [1.0090295, 0.250001];
        assert!(validate_seam_copies(&mesh, &rest).is_ok());
        mesh.vertices[3].uv = [1.00904, 0.25];
        assert!(validate_seam_copies(&mesh, &rest).is_ok());
    }
}
