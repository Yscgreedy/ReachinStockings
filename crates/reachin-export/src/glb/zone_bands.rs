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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrintSpec {
    version: u32,
    chart_map_sha256: String,
    prints: Vec<FacePrint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FacePrint {
    source_triangle: u32,
    enabled: bool,
    dye_coverage: f64,
    linear_rgb: [f64; 3],
}

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Roughness(f32),
    Print([f32; 3]),
}

pub(crate) struct Plan {
    factors: [BTreeMap<usize, Effect>; 3],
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
    ) -> Result<Option<Self>, String> {
        let value = unique_json(input)?;
        if value["version"] == 2 {
            if value["prints"].as_array().is_none_or(|items| items.iter().any(|p| !p.is_object())) {
                return Err("prints must be an array of objects".into());
            }
            let spec: PrintSpec = serde_json::from_value(value).map_err(|e| e.to_string())?;
            return Self::print(input, spec, map, faces, retained);
        }
        let spec: Finish = serde_json::from_value(value).map_err(|e| e.to_string())?;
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
        let mut factors: [BTreeMap<usize, Effect>; 3] = Default::default();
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
                    if factors[lod].insert(id, Effect::Roughness(factor)).is_some() {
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
        Ok(Some(Self { factors, receipt: json!({"version":1,"sampling":"authored_face_centroid",
            "input_sha256":sha(input),"nominal_panel":report,"faces":records}) }))
    }

    // One explicit full triangle. The centroid is provenance, not a UV mask.
    fn print(
        input: &[u8], spec: PrintSpec, map: &ChartMap, faces: &[SourceFaceReference],
        retained: &RetainedLodReference,
    ) -> Result<Option<Self>, String> {
        let chart = map.checked_chart();
        if spec.version != 2 || spec.chart_map_sha256 != sha(&map.input_bytes()) {
            return Err("invalid face print chart digest".into());
        }
        let ink = match spec.prints.as_slice() {
            [] => return Ok(None),
            [ink] => ink,
            _ => return Err("at most one face print".into()),
        };
        if !(0.0..=1.0).contains(&ink.dye_coverage)
            || ink.linear_rgb.iter().any(|v| !(0.0..=1.0).contains(v))
        {
            return Err("print dye coverage and linear RGB must be in [0,1]".into());
        }
        if !ink.enabled || ink.dye_coverage == 0.0 || ink.linear_rgb == [1.; 3] {
            return Ok(None);
        }
        if map.authored_face_count() != 1 || chart.identity().mapping_version != 1
            || !matches!(chart.identity().region, Region::Knee | Region::Ankle)
            || chart.course_end() != CourseEnd::HalfOpen
            || u64::from(chart.rest().needles.get()) * u64::from(chart.rest().courses.get()) > 1_000_000
        {
            return Err("print requires one bounded half-open knee or ankle face".into());
        }
        let source = ink.source_triangle;
        let reference = map.authored_reference(source).ok_or("print source not authored")?;
        reserve(reference, &mut Vec::new())?;
        let mut matches = faces.iter().enumerate().filter(|(_, f)| f.source_triangle == source);
        let (i, face) = matches.next().ok_or("missing print source")?;
        if matches.next().is_some() || face.barycentric != [[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]] {
            return Err("print rejects split or clipped faces".into());
        }
        let sample = map.replay_sample(source, face.source_vertices, [1./3.; 3])?;
        let mut ids = [i; 3];
        for (dst, fates) in ids[1..].iter_mut().zip([&retained.lod1, &retained.lod2]) {
            let Some(FaceRetention::Retained { output_triangle }) = fates.get(i) else {
                return Err("print source not retained at every LOD".into());
            };
            *dst = *output_triangle as usize;
        }
        // Linear subtractive tint only. Neither support nor opacity is rescaled.
        let rgb = ink.linear_rgb.map(|c| (1. - ink.dye_coverage * (1. - c)) as f32);
        if rgb == [1.; 3] {
            return Err("print below factor precision".into());
        }
        Ok(Some(Self {
            factors: ids.map(|id| BTreeMap::from([(id, Effect::Print(rgb))])),
            receipt: json!({"version":2,"sampling":"whole_retained_face",
                "input_sha256":sha(input),"chart_map_sha256":spec.chart_map_sha256,
                "faces":[{"source_triangle":source,"source_vertices":face.source_vertices,
                    "triangles":ids,"centroid_address":sample.reference.address,
                    "dye_coverage":ink.dye_coverage,"linear_rgb":ink.linear_rgb,
                    "base_color_factor":[rgb[0],rgb[1],rgb[2],1.0]}]}),
        }))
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
        let factor = |i| self.factors[lod].get(&i).copied();
        let first_new = g["accessors"].as_array().unwrap().len();
        while start < count/3 {
            let value = factor(start);
            let mut end = start + 1;
            while end < count/3 && factor(end) == value { end += 1; }
            let slot = if let Some(effect) = value {
                let key = match effect {
                    Effect::Roughness(v) => (v.to_bits(), None),
                    Effect::Print(rgb) => {
                        if base["pbrMetallicRoughness"].get("baseColorFactor").is_some() {
                            return Err("print requires implicit white base factor".into());
                        }
                        (0, Some(rgb.map(f32::to_bits)))
                    }
                };
                *slots.entry(key).or_insert_with(|| {
                    let mut mat = base.clone();
                    mat["name"] = json!(format!("Zone_finish_{}", materials.len()));
                    let pbr = &mut mat["pbrMetallicRoughness"];
                    match effect {
                        Effect::Roughness(v) => pbr["roughnessFactor"] = json!(v),
                        Effect::Print([r,g,b]) => pbr["baseColorFactor"] = json!([r,g,b,1.0]),
                    }
                    materials.push(mat);
                    materials.len()-1
                })
            } else { 0 };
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
