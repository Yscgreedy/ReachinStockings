//! Optional marker SVG for one authored CC0 neutral mannequin.
//! This never runs the garment mesher or modifies the source mesh.
use reachin_body::{BodyProfile, ImportedBodyMesh};
use reachin_geometry::foot_frame::{FootObservation, NeutralBodyFrame, diagnose_neutral_feet};
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;

const FIXTURES: [(&str, &str); 3] = [
    (
        "standard",
        include_str!("../../reachin-body/assets/mannequins/cc0_female_lower.obj"),
    ),
    (
        "generic",
        include_str!("../../reachin-body/assets/mannequins/cc0_female_generic_lower.obj"),
    ),
    (
        "athletic",
        include_str!("../../reachin-body/assets/mannequins/cc0_female_athletic_lower.obj"),
    ),
];

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    let [_, mannequin, output] = args.as_slice() else {
        return Err("usage: foot_frame_diagnostic <standard|generic|athletic> <new.svg>".into());
    };
    let (_, source) = FIXTURES
        .iter()
        .find(|(name, _)| name == mannequin)
        .ok_or("choose standard, generic, or athletic")?;
    let body = ImportedBodyMesh::from_obj(source)?;
    let (rest, _, indices, _, _) = body
        .preview_mesh_override()
        .ok_or("missing neutral body mesh")?;
    let positions: Vec<_> = rest
        .into_iter()
        .map(|p| p.to_array().map(f64::from))
        .collect();
    let (triangles, leftover) = indices.as_chunks::<3>();
    if !leftover.is_empty() {
        return Err("non-triangular body index list".into());
    }
    let observed = diagnose_neutral_feet(
        &positions,
        triangles,
        NeutralBodyFrame {
            sagittal_origin_m: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            toward_left: [1.0, 0.0, 0.0],
        },
    )
    .map_err(|e| format!("foot diagnostic input: {e:?}"))?;
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"760\" height=\"470\" \
         viewBox=\"0 0 760 470\"><rect width=\"760\" height=\"470\" fill=\"#f7fafc\"/>\
         <g font-family=\"system-ui,sans-serif\" font-size=\"13\" fill=\"#2d3748\">",
    );
    writeln!(
        svg,
        "<text x=\"23\" y=\"27\">{mannequin}: neutral CC0 feet, top view (diagnostic only)</text>\
         <text x=\"23\" y=\"450\">Gray: low vertices; blue: forefoot section; green: candidate loop; orange: distal peaks; ×: ankle band; H/P: heel/plantar bands.</text>"
    )
    .unwrap();
    let floor = positions.iter().map(|p| p[1]).reduce(f64::min).unwrap();
    for &p in positions.iter().filter(|p| p[1] - floor < 0.10) {
        let [x, y] = view(p);
        writeln!(
            svg,
            "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"1.1\" fill=\"#a0aec0\"/>"
        )
        .unwrap();
    }
    for (i, side) in [&observed.left, &observed.right].into_iter().enumerate() {
        let status = side
            .fallback
            .map(|reason| format!("fallback: {reason:?}"))
            .unwrap_or_else(|| format!("supported observation, score {:.3}", side.confidence));
        writeln!(
            svg,
            "<text x=\"{}\" y=\"414\">{:?}: {status}</text>",
            23 + i * 370,
            side.side,
        )
        .unwrap();
        if let Some(frame) = &side.frame {
            let a = frame.ankle_band_center_m;
            let b = std::array::from_fn(|i| a[i] + 0.04 * frame.forward[i]);
            let [x0, y0] = view(a);
            let [x1, y1] = view(b);
            writeln!(
                svg,
                "<line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"#4a5568\" stroke-width=\"2\"/>"
            )
            .unwrap();
            for (position, label) in [
                (a, "×"),
                (frame.heel_band_center_m, "H"),
                (frame.plantar_band_center_m, "P"),
            ] {
                let [x, y] = view(position);
                writeln!(svg, "<text x=\"{x:.2}\" y=\"{y:.2}\">{label}</text>").unwrap();
            }
        }
        markers(&mut svg, side);
        println!(
            "{:?}: {status}; axis={:?}; transition={:?}; distal_peaks={}",
            side.side,
            side.frame.as_ref().map(|frame| frame.forward),
            side.transition_candidate
                .as_ref()
                .map(|cut| (cut.s_interval_m, cut.evidence)),
            side.distal_peak_candidates.len(),
        );
    }
    svg.push_str("</g></svg>");
    // Fail rather than overwrite a user-supplied path.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .and_then(|mut file| file.write_all(svg.as_bytes()))
        .map_err(|e| format!("cannot create diagnostic SVG: {e}"))
}

fn view([x, _, z]: [f64; 3]) -> [f64; 2] {
    [380.0 + 1220.0 * x, 350.0 - 1220.0 * z]
}

fn markers(svg: &mut String, side: &FootObservation) {
    let sections = [
        (side.forefoot_section.as_ref(), "#3182ce"),
        (
            side.transition_candidate
                .as_ref()
                .map(|t| &t.candidate_section),
            if side.fallback.is_some() {
                "#c05621"
            } else {
                "#2f855a"
            },
        ),
    ];
    for (section, color) in sections {
        if let Some(section) = section {
            write!(
                svg,
                "<polygon fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" points=\""
            )
            .unwrap();
            for &p in &section.ring_m {
                let [x, y] = view(p);
                write!(svg, "{x:.2},{y:.2} ").unwrap();
            }
            svg.push_str("\"/>");
        }
    }
    for peak in &side.distal_peak_candidates {
        let [x, y] = view(peak.surface_witness_m);
        writeln!(
            svg,
            "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"4\" fill=\"#dd6b20\"/>"
        )
        .unwrap();
    }
}
