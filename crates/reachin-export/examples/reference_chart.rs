use std::{env, fs, path::Path, process::ExitCode};

use glam::{DVec3, Vec2, Vec3};
use reachin_body::BodySource;
use reachin_core::{ExportFitBasis, GarmentClass, Recipe, SCHEMA_VERSION, strain::Reference};
use reachin_geometry::{GeneratedMesh, generate_stocking_assets_for_body, strain};
use serde_json::{Value, json};

const USAGE: &str =
    "Usage: cargo run --release -p reachin-export --example reference_chart -- RECIPE.rsk.json";
const AREA_RANGE: [f32; 2] = [0.75, 2.8];
const BANDS: [(&str, f32); 7] = [
    ("toe_floor", 0.02),
    ("foot_heel", 0.14),
    ("ankle_band", 0.25),
    ("calf_band", 0.45),
    ("knee_band", 0.58),
    ("thigh_band", 0.78),
    ("upper_band", 1.0),
];

fn band(s: f32) -> usize {
    BANDS.iter().position(|&(_, hi)| s < hi).unwrap_or(BANDS.len() - 1)
}

#[derive(Default)]
struct Samples {
    values: Vec<f32>,
    skipped: usize,
}

impl Samples {
    fn push(&mut self, area: Option<f32>) {
        match area {
            Some(area) if area.is_finite() && area > 0.0 => self.values.push(area),
            _ => self.skipped += 1,
        }
    }

    fn report(&mut self) -> Value {
        let [lo, hi] = AREA_RANGE;
        self.values.sort_unstable_by(f32::total_cmp);
        let n = self.values.len();
        let below = self.values.partition_point(|&x| x < lo);
        let above = n - self.values.partition_point(|&x| x <= hi);
        let fraction = |count| (n > 0).then(|| count as f64 / n as f64);
        let quantile = |q: f64| {
            (n > 0).then(|| self.values[(q * (n - 1) as f64).floor() as usize])
        };
        json!({
            "valid": n,
            "unavailable": self.skipped,
            "below_min": below,
            "above_max": above,
            "below_min_fraction_of_valid": fraction(below),
            "above_max_fraction_of_valid": fraction(above),
            "j_p50": quantile(0.50),
            "j_p90": quantile(0.90),
            "j_p99": quantile(0.99),
            "j_max": self.values.last(),
        })
    }
}

#[derive(Default)]
struct Region {
    face: Samples,
    vertex: Samples,
    invalid_reference_faces: usize,
    invalid_deformed_faces: usize,
    worn_area: f64,
    valid_worn_area: f64,
    valid_reference_area: f64,
    above_worn_area: f64,
    below_worn_area: f64,
}

struct FaceSample {
    j: Option<f32>,
    reference_degenerate: bool,
    reference_area: f64,
    worn_area: f64,
}

impl Region {
    fn add_face(&mut self, sample: &FaceSample) {
        self.face.push(sample.j);
        self.worn_area += sample.worn_area;
        if sample.reference_degenerate {
            self.invalid_reference_faces += 1;
        } else if let Some(j) = sample.j {
            self.valid_worn_area += sample.worn_area;
            self.valid_reference_area += sample.reference_area;
            if j > AREA_RANGE[1] {
                self.above_worn_area += sample.worn_area;
            } else if j < AREA_RANGE[0] {
                self.below_worn_area += sample.worn_area;
            }
        } else {
            self.invalid_deformed_faces += 1;
        }
    }

    fn report(&mut self) -> Value {
        let ratio = |a, b| (b > 0.0).then(|| a / b);
        json!({
            "raw_face_j": self.face.report(),
            "smoothed_vertex_j": self.vertex.report(),
            "invalid_reference_faces": self.invalid_reference_faces,
            "invalid_deformed_faces": self.invalid_deformed_faces,
            "total_worn_triangle_area_m2": self.worn_area,
            "valid_worn_triangle_area_m2": self.valid_worn_area,
            "valid_projected_reference_triangle_area_m2": self.valid_reference_area,
            "valid_worn_to_projected_reference_area_ratio": ratio(self.valid_worn_area, self.valid_reference_area),
            "above_max_fraction_of_valid_worn_area": ratio(self.above_worn_area, self.valid_worn_area),
            "below_min_fraction_of_valid_worn_area": ratio(self.below_worn_area, self.valid_worn_area),
        })
    }
}

fn audit(mesh: &GeneratedMesh, reference: Reference) -> Value {
    let mut total = Region::default();
    let mut regions: [Region; BANDS.len()] = std::array::from_fn(|_| Region::default());
    let units = Vec2::from_array(reference.metres);
    for &tri in mesh.indices.as_chunks::<3>().0 {
        let vertices = tri.map(|i| &mesh.vertices[i as usize]);
        let uv = vertices.map(|v| Vec2::from_array(v.uv));
        let p = vertices.map(|v| Vec3::from_array(v.position));
        let a = (uv[1] - uv[0]) * units;
        let b = (uv[2] - uv[0]) * units;
        let det = a.perp_dot(b);
        let reference_degenerate = !det.is_finite() || det.abs() <= 1e-6 * a.length() * b.length();
        let [x, y, z] = p.map(DVec3::from);
        let worn_area = 0.5 * (y - x).cross(z - x).length();
        let sample = FaceSample {
            j: strain::triangle(p, uv, reference).map(|s| s.area),
            reference_degenerate,
            reference_area: 0.5 * f64::from(det.abs()),
            worn_area: if worn_area.is_finite() { worn_area } else { 0.0 },
        };
        total.add_face(&sample);
        let s = vertices.iter().map(|v| v.s_param / 3.0).sum();
        regions[band(s)].add_face(&sample);
    }

    let metrics = strain::vertex_metrics(&mesh.vertices, &mesh.indices);
    for (v, metric) in mesh.vertices.iter().zip(metrics) {
        let j = Some(metric[3] / (units.x * units.y));
        total.vertex.push(j);
        regions[band(v.s_param)].vertex.push(j);
    }

    let mut lower = 0.0;
    let bands: Vec<_> = regions.iter_mut().zip(BANDS).map(|(region, (label, upper))| {
        let mut report = region.report();
        report["label"] = json!(label);
        report["range_s"] = json!([lower, upper]);
        lower = upper;
        report
    }).collect();
    json!({ "overall": total.report(), "bands": bands })
}

fn report(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Read recipe failed: {e}"))?;
    let mut recipe = Recipe::from_json(&raw).map_err(|e| format!("Invalid recipe: {e}"))?;
    if recipe.schema_version != SCHEMA_VERSION || recipe.garment_class != GarmentClass::Stocking {
        return Err("Expected a supported stocking recipe version".into());
    }
    recipe.sanitize();
    if recipe.export.fit_basis == ExportFitBasis::TargetNeutral {
        recipe.silhouette.thigh_squish = 0.0;
    }
    let reference = Reference::from_recipe(&recipe).ok_or("Invalid relaxed chart reference")?;
    let source = BodySource::from_recipe(&recipe)?;
    let body = source.load()?;
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("No garment triangles at this cut range on the selected body".into());
    }
    let mut report = audit(&assets.lod0, reference);
    report["schema_version"] = json!(1);
    report["basis"] = json!("static_lod0_bind_geometry_with_export_fit_basis");
    report["mannequin"] = json!(source.manifest_id());
    report["fit_basis"] = json!(recipe.export.fit_basis);
    report["coverage_s"] = json!(recipe.silhouette.coverage_bounds());
    report["reference_metres_per_uv_unit"] = json!(reference.metres);
    report["optical_area_proxy_range"] = json!(AREA_RANGE);
    Ok(report)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--help" {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() != 1 {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    match report(Path::new(&args[0])) {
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

    #[test]
    fn classifies_strain_invalid_charts_and_empty_bins() {
        let mut mesh = GeneratedMesh {
            name: String::new(),
            vertices: vec![],
            quads: vec![],
            indices: vec![],
            squish_morph_deltas: vec![],
        };
        for (offset, (s, scale, collinear)) in [
            (0.01, 3.0, false),
            (0.31, 1.0, false),
            (0.51, 0.5, false),
            (0.71, 1.0, true),
            (0.91, 0.0, false),
        ].into_iter().enumerate() {
            let i = mesh.vertices.len() as u32;
            for ([x,y], uv) in [[0.0,0.0], [1.0,0.0], [0.0,1.0]].into_iter().zip(
                if collinear { [[0.0,0.0], [1.0,0.0], [0.5,0.0]] }
                else { [[0.0,0.0], [1.0,0.0], [0.0,1.0]] },
            ) {
                mesh.vertices.push(GarmentVertex {
                    position: [10.0 * offset as f32 + x*scale, y, 0.0],
                    uv,
                    s_param: s,
                    ..GarmentVertex::zeroed()
                });
            }
            mesh.indices.extend([i,i+1,i+2]);
        }
        let ref_chart = Reference { metres: [1.0; 2], frequency: [1.0; 2] };
        let output = audit(&mesh, ref_chart);
        let total = &output["overall"];
        let face = &total["raw_face_j"];
        assert_eq!((face["valid"].as_u64(), face["unavailable"].as_u64()), (Some(3), Some(2)));
        assert_eq!(face["above_max"], 1);
        assert_eq!(face["below_min"], 1);
        assert_eq!(face["j_max"], 3.0);
        assert_eq!(total["smoothed_vertex_j"]["valid"], 9);
        assert_eq!(total["smoothed_vertex_j"]["above_max"], 3);
        assert_eq!(total["invalid_reference_faces"], 1);
        assert_eq!(total["invalid_deformed_faces"], 1);
        assert_eq!(total["valid_worn_triangle_area_m2"], 2.25);
        assert_eq!(total["valid_projected_reference_triangle_area_m2"], 1.5);
        assert_eq!(total["above_max_fraction_of_valid_worn_area"], 2.0/3.0);
        assert_eq!(output["bands"][0]["raw_face_j"]["above_max"], 1);
        assert_eq!(output["bands"][4]["raw_face_j"]["below_min"], 1);
        assert!(output["bands"][2]["raw_face_j"]["j_p50"].is_null());
    }
}
