//! Sparse, face-constant finish on exact retained roots. No UV inversion.
use super::{GlbDocument, pack_glb};
use crate::{chart_reference::{ChartMap, unique_json}, regional_fit::sha};
use reachin_core::{
    fabric::Fabric, knit_structure::{Pattern, Extra}, product::{Asset, AssetRef, Material},
    product_compiler::zones::{self, Binding, Domain, Mask, Mode, Panel, Program, Rule, Zone},
    sizing::Region, stitch_chart::{CourseEnd, TriangleReference},
};
use reachin_geometry::{FaceRetention, RetainedLodReference, SourceFaceReference};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    version: u32,
    chart_map_sha256: String,
    nominal_cotton_tex: f64,
    diameter_mm: f64,
    bands: Vec<Band>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    craft: AssetRef,
    start_course: u32,
    courses: u32,
    feather_courses: f64,
    roughness_factor: f64,
}

pub(crate) struct Plan {
    factors: [BTreeMap<usize, f32>; 3],
    pub receipt: Value,
}

// Conservative disjointness proof. Even distinct faces whose chart bounding
// boxes touch are outside this first delivery. No unwrapping or projection.
fn reserve(reference: &TriangleReference, boxes: &mut Vec<[f64; 4]>) -> Result<(), String> {
    let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for c in &reference.corners {
        if c.u_winding != 0 {
            return Err("zone finish rejects winding".into());
        }
        for (axis, coordinate) in [c.address.needle, c.address.course].iter().enumerate() {
            let x = f64::from(coordinate.index) + coordinate.fraction;
            bounds[axis] = bounds[axis].min(x);
            bounds[axis + 2] = bounds[axis + 2].max(x);
        }
    }
    if boxes.iter().any(|b| {
        b[0] <= bounds[2] && b[2] >= bounds[0] && b[1] <= bounds[3] && b[3] >= bounds[1]
    }) {
        return Err("zone chart boxes overlap or touch".into());
    }
    boxes.push(bounds);
    Ok(())
}

impl Plan {
    pub fn compile(
        input: &[u8], product: &AssetRef, map: &ChartMap, faces: &[SourceFaceReference],
        retained: &RetainedLodReference,
    ) -> Result<Self, String> {
        let spec: Finish = serde_json::from_value(unique_json(input)?).map_err(|e| e.to_string())?;
        let chart = map.checked_chart();
        let zone = match chart.identity().region {
            Region::Knee => Zone::Knee,
            Region::Ankle => Zone::Ankle,
            _ => return Err("zone finish supports only knee or ankle".into()),
        };
        let n = chart.rest().needles.get();
        let h = chart.rest().courses.get();
        if spec.version != 1 || spec.chart_map_sha256 != sha(&map.input_bytes())
            || chart.course_end() != CourseEnd::HalfOpen || chart.identity().mapping_version != 1
            || !(1..=8).contains(&spec.bands.len()) || map.authored_face_count() > 256
            || u64::from(n) * u64::from(h) > 1_000_000
        {
            return Err("invalid zone version, chart digest, boundaries or budget".into());
        }
        // Explicit nominal reference swatch only. The garment solver yarn stays intact.
        let cotton = Material::SpunCotton { yarn_tex: spec.nominal_cotton_tex };
        let program = Asset {
            key: AssetRef { id: "nominal-jersey".into(), revision: 1 },
            data: Program {
                fabric: Fabric::try_from(cotton.fabric_uses()?)?,
                pattern: Pattern::Jersey,
                extra: Extra::None,
                diameter_mm: spec.diameter_mm,
            },
        };
        let base = Binding {
            zone, program: program.key.clone(),
            craft: AssetRef { id: "ground".into(), revision: 1 },
        };
        let mut rules = vec![];
        for (i, band) in spec.bands.iter().enumerate() {
            if !(0.0..1.0).contains(&band.roughness_factor) || band.craft == base.craft
                || spec.bands[..i].iter().any(|old| old.craft == band.craft)
            {
                return Err("invalid zone roughness or duplicate craft".into());
            }
            rules.push(Rule {
                binding: Binding { craft: band.craft.clone(), ..base.clone() },
                mode: Mode::Replace,
                mask: Mask::Band {
                    start: [0, band.start_course], count: [n, band.courses],
                    feather: [0., band.feather_courses],
                },
            });
        }
        let panel = Panel { domain: Domain::Leg(chart.clone()), base, rules, keep_courses: 0..h };
        let report = zones::compile(product, &[panel], &[program], |_, _| None)?;
        let compiled = &report.panels[0];
        if compiled.rows().iter().any(|row| row.unsupported.is_some()) {
            return Err("unsupported finish program".into());
        }
        let mut factors: [BTreeMap<usize, f32>; 3] = Default::default();
        let mut records = vec![];
        let mut boxes = vec![];
        for face in faces {
            let Some(reference) = map.authored_reference(face.source_triangle) else { continue };
            if face.barycentric != [[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]] {
                return Err("zone finish rejects clipped faces".into());
            }
            reserve(reference, &mut boxes)?;
        }
        for (i, face) in faces.iter().enumerate() {
            if map.authored_reference(face.source_triangle).is_none() { continue; }
            let sample = map.replay_sample(face.source_triangle, face.source_vertices, [1./3.; 3])?;
            let mix = compiled.at_address(&sample.reference, None)?;
            let factor = (mix.weights[0] + spec.bands.iter().zip(&mix.weights[1..])
                .map(|(b,w)| w * b.roughness_factor).sum::<f64>()) as f32;
            let mut indices = vec![i];
            for fates in [&retained.lod1, &retained.lod2] {
                let Some(FaceRetention::Retained { output_triangle }) = fates.get(i) else {
                    return Err(format!("zone source {} not retained at every LOD", face.source_triangle));
                };
                indices.push(*output_triangle as usize);
            }
            if factor < 1.0 {
                for (lod, &id) in indices.iter().enumerate() {
                    if factors[lod].insert(id, factor).is_some() {
                        return Err("duplicate zone output triangle".into());
                    }
                }
            }
            records.push(json!({"source_triangle":face.source_triangle,"triangles":indices,
                "address":sample.reference.address,"weights":mix.weights,"roughness_factor":factor}));
        }
        if records.len() != map.authored_face_count() || factors[0].is_empty() {
            return Err("zone finish has no effective retained coverage".into());
        }
        Ok(Self { factors, receipt: json!({"version":1,"sampling":"authored_face_centroid",
            "input_sha256":sha(input),"nominal_panel":report,"faces":records}) })
    }

    pub fn pack(&self, lod: usize, doc: &GlbDocument) -> Result<Vec<u8>, String> {
        let mut g = doc.gltf.clone();
        let [primitive] = g["meshes"][0]["primitives"].as_array().ok_or("missing primitives")?.as_slice()
            else { return Err("expected a single stocking primitive".into()) };
        let index = primitive["indices"].as_u64().ok_or("missing indices")? as usize;
        let accessor = g["accessors"][index].clone();
        let count = accessor["count"].as_u64().ok_or("missing index count")? as usize;
        if accessor["componentType"] != 5125 || accessor["type"] != "SCALAR" || !count.is_multiple_of(3)
            || accessor.get("byteOffset").is_some() || primitive["material"] != 0
            || g["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"] != 1.0
            || self.factors[lod].keys().any(|&id| id >= count/3)
        {
            return Err("unsupported zone GLB layout".into());
        }
        // Only these companion GLBs omit the legacy single-material receipt.
        let mut base = g["materials"][0].clone();
        base.as_object_mut().unwrap().remove("extras");
        let mut materials = vec![base.clone()];
        let mut slots = BTreeMap::new();
        let mut primitives = vec![];
        let mut slices = vec![];
        let mut start = 0;
        let factor = |i| self.factors[lod].get(&i).copied().unwrap_or(1.);
        let first_new = g["accessors"].as_array().unwrap().len();
        while start < count/3 {
            let value = factor(start);
            let mut end = start + 1;
            while end < count/3 && factor(end) == value { end += 1; }
            let slot = if value == 1. { 0 } else {
                *slots.entry(value.to_bits()).or_insert_with(|| {
                    let mut mat = base.clone();
                    mat["name"] = json!(format!("Zone_finish_{}", materials.len()));
                    mat["pbrMetallicRoughness"]["roughnessFactor"] = json!(value);
                    materials.push(mat);
                    materials.len()-1
                })
            };
            let mut slice = accessor.clone();
            slice["byteOffset"] = json!(start * 12);
            slice["count"] = json!((end-start) * 3);
            let mut part = (*primitive).clone();
            // Replace the first accessor in place. Later runs append after all
            // original attributes, skin matrices, tangents and morph targets.
            let id = if slices.is_empty() { index } else { first_new + slices.len() - 1 };
            part["indices"] = json!(id);
            part["material"] = json!(slot);
            primitives.push(part);
            slices.push(slice);
            start = end;
        }
        g["accessors"][index] = slices.remove(0);
        g["accessors"].as_array_mut().unwrap().extend(slices);
        g["meshes"][0]["primitives"] = Value::Array(primitives);
        g["materials"] = Value::Array(materials);
        Ok(pack_glb(g, doc.bin.clone()))
    }
}
