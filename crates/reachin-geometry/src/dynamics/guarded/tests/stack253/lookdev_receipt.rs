//! Optional read-only handoff from the accepted #253 fixture, after all rollback checks.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, fs::File, io::Write};

pub(super) fn write(
    path: &OsStr,
    recipe: &Recipe,
    body: &crate::GeneratedMesh,
    reference: &Reference,
    inner: &Envelope,
    outer: &Envelope,
    report: &Report,
) -> std::io::Result<()> {
    let (chart, side, _, physical) = reference.chart();
    assert_eq!(side, LegSide::Left);
    assert_eq!(report.verdict, Verdict::CertifiedClear);
    let minimum = report
        .candidates
        .iter()
        .filter(|c| c.class == contact::Class::InterPiece)
        .map(|c| c.start.distance_m)
        .reduce(f64::min)
        .unwrap();
    assert!(minimum > 0.0002);
    let instance = |id, order, e: &Envelope| {
        json!({"id":id,"order":order,"side":"left",
            "middle":e.middle().iter().map(|p|p.to_array()).collect::<Vec<_>>()})
    };
    let receipt = json!({
        "schema":"reachin.qa.generic-left-stack/1",
        "space":"canonical-rh-y-up-m",
        "recipe":recipe,
        "body":{"positions":body.vertices.iter().map(|v|v.position).collect::<Vec<_>>(),
                "indices":body.indices},
        "chart":{"indices":chart.indices, "physical":physical,
                 "uv":chart.vertices.iter().map(|v|v.uv).collect::<Vec<_>>(),
                 "stretch":chart.vertices.iter().map(|v|v.stretch).collect::<Vec<_>>(),
                 "s":chart.vertices.iter().map(|v|v.s_param).collect::<Vec<_>>()},
        "pieces":[instance("inner", 0, inner),instance("outer", 1, outer)],
        "lease":{"fixture":"stack253::relaxed_left", "status":"CertifiedClear",
                 "hard_middle_m":0.0002,"min_middle_m":minimum,
                 "initial_outer_standoff_m":0.0005,"accepted_outer_standoff_m":0.00048,
                 "rejected_outer_standoff_m":0.000401,"inner_standoff_m":0.0002,
                 "nominal_thickness_m":[0.00015,0.00015],
                 "candidates":report.candidates.len(),"certificates":report.certificates}
    });
    let data = serde_json::to_vec(&receipt)?;
    let mut out = File::create_new(path)?;
    out.write_all(&data)?;
    out.sync_all()?;
    eprintln!(
        "STACK253_LOOKDEV sha256={} bytes={}",
        Sha256::digest(&data)
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>(),
        data.len()
    );
    Ok(())
}
