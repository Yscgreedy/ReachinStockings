use reachin_core::{
    industrial::IndustrialSpec,
    tension::{Axis, Tension},
};
use serde_json::{Value, json};

pub(crate) fn coupon_report(spec: &IndustrialSpec) -> Result<Value, String> {
    let authored = spec
        .tension
        .as_ref()
        .ok_or("The industrial spec has no tension profile")?;
    let effective = spec
        .effective_tension_profile()
        .ok_or("Invalid tension model")?;
    let table = effective.table().ok_or("Invalid tension model")?;
    let cases = [
        ("reference", [1., 1.], 0.),
        ("hoop_fixed_axial", [1.5, 1.], 0.),
        ("axial_fixed_hoop", [1., 1.5], 0.),
        ("equal_biaxial", [1.5, 1.5], 0.),
        ("positive_cosine_shear", [1., 1.], 0.25),
        ("negative_cosine_shear", [1., 1.], -0.25),
    ]
    .map(|(case, stretch, shear)| json!({
        "case": case,
        "stretch": stretch,
        "shear_cosine": shear,
        "resultants_n_per_m": table.stress(stretch, shear),
        "branch_work_j_per_m2": table.branch_work(stretch, shear),
    }));
    Ok(json!({
        "version": 1,
        "kind": "synthetic_constitutive_diagnostic",
        "fabric_source_label": spec.fabric_source,
        "nominal_stiffness_multiplier": spec.mechanical_stiffness_scale(),
        "authored_stiffness_scale": authored.stiffness_scale,
        "effective_stiffness_scale": effective.stiffness_scale,
        "resultant_order": ["hoop", "axial", "cosine_shear"],
        "tabulated_previous_peak": effective.previous_peak,
        "tabulated_cases": cases,
        "coupon_history": {
            "initial_state": "relaxed_reset",
            "model": "isolated_uniaxial_sliding_springs",
            "hoop": coupon_series(&effective.hoop, effective.stiffness_scale[0])?,
            "axial": coupon_series(&effective.axial, effective.stiffness_scale[1])?,
        },
    }))
}

fn coupon_series(axis: &Axis, scale: f32) -> Result<Value, String> {
    let mut history = Tension::new(&axis.springs, axis.gauge_mm).ok_or("Invalid coupon axis")?;
    let path = [
        ("start", 1.),
        ("load", 1.25),
        ("peak", 1.5),
        ("hold", 1.5),
        ("unload", 1.25),
        ("return", 1.),
        ("reload", 1.25),
    ];
    let samples = path
        .into_iter()
        .map(|(phase, stretch)| {
            let length = axis.gauge_mm * stretch;
            let force = history.advance(length).ok_or("Invalid coupon length")? * f64::from(scale);
            Ok::<_, String>(json!({
                "phase": phase,
                "stretch": stretch,
                "length_mm": length,
                "force_n": force,
                "resultant_n_per_m": force * 1000.0 / axis.width_mm,
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "gauge_mm": axis.gauge_mm,
        "width_mm": axis.width_mm,
        "samples": samples,
    }))
}
