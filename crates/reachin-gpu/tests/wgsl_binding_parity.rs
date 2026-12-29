//! Source-level WGSL <-> Rust `renderer.rs` bind-group slot and uniform layout parity checks.
//!
//! Runs purely on CPU without requiring a GPU adapter so it executes in headless CI.

use std::{collections::BTreeMap, fs, path::PathBuf};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_rel(rel: &str) -> String {
    let path = manifest_dir().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn parse_wgsl_bindings(wgsl: &str) -> BTreeMap<u32, Vec<u32>> {
    let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut scan = wgsl;
    while let Some(g_pos) = scan.find("@group(") {
        let after_g = &scan[g_pos + "@group(".len()..];
        let g_end = after_g.find(')').expect("unclosed @group(");
        let group: u32 = after_g[..g_end].trim().parse().expect("invalid group index");
        let after_gp = &after_g[g_end + 1..];
        let b_pos = after_gp
            .find("@binding(")
            .expect("expected @binding( after @group(");
        let after_b = &after_gp[b_pos + "@binding(".len()..];
        let b_end = after_b.find(')').expect("unclosed @binding(");
        let binding: u32 = after_b[..b_end]
            .trim()
            .parse()
            .expect("invalid binding index");
        groups.entry(group).or_default().push(binding);
        scan = &after_b[b_end + 1..];
    }
    for slots in groups.values_mut() {
        slots.sort_unstable();
    }
    groups
}

fn parse_rust_bgl_bindings(renderer_src: &str, label: &str) -> Vec<u32> {
    let needle = format!("label: Some(\"{label}\")");
    let start = renderer_src
        .find(&needle)
        .unwrap_or_else(|| panic!("missing BindGroupLayoutDescriptor label '{label}'"));
    let slice = &renderer_src[start..];
    // Scope to this `create_bind_group_layout` call by stopping at `});`.
    let end = slice
        .find("});")
        .unwrap_or_else(|| panic!("unterminated BindGroupLayoutDescriptor for '{label}'"));
    let block = &slice[..end];

    let mut bindings = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("binding:") {
            let num = rest
                .trim()
                .trim_end_matches(',')
                .parse::<u32>()
                .unwrap_or_else(|e| panic!("invalid binding index in '{trimmed}': {e}"));
            bindings.push(num);
        }
    }
    bindings.sort_unstable();
    bindings
}

fn parse_preview_rows(bundle_src: &str) -> usize {
    for line in bundle_src.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("pub const PREVIEW_ROWS: usize = ") {
            let val = rest.trim_end_matches(';').trim();
            return val.parse::<usize>().unwrap_or_else(|e| {
                panic!("invalid PREVIEW_ROWS value '{val}': {e}");
            });
        }
    }
    panic!("missing PREVIEW_ROWS in src/bundle.rs");
}

fn wgsl_uniform_size(wgsl: &str, struct_name: &str) -> usize {
    let header = format!("struct {struct_name} {{");
    let start = wgsl
        .find(&header)
        .unwrap_or_else(|| panic!("missing WGSL struct {struct_name}"));
    let body = &wgsl[start + header.len()..];
    let end = body
        .find("};")
        .unwrap_or_else(|| panic!("unterminated WGSL struct {struct_name}"));
    let mut bytes = 0usize;
    for raw_line in body[..end].lines() {
        let line = raw_line.split("//").next().unwrap_or(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let (_, ty) = line
            .split_once(':')
            .unwrap_or_else(|| panic!("malformed WGSL field '{line}' in {struct_name}"));
        let ty = ty.trim().trim_end_matches(',');
        bytes += if ty == "mat4x4<f32>" {
            64
        } else if ty == "vec4<f32>" || ty == "vec4<u32>" {
            16
        } else if let Some(inner) = ty.strip_prefix("array<").and_then(|s| s.strip_suffix('>')) {
            let (elem, count) = inner
                .split_once(',')
                .unwrap_or_else(|| panic!("malformed WGSL array '{ty}' in {struct_name}"));
            let count: usize = count.trim().parse().expect("invalid WGSL array length");
            let elem_size = match elem.trim() {
                "mat4x4<f32>" => 64,
                "vec4<f32>" | "vec4<u32>" => 16,
                other => panic!("unsupported WGSL array element '{other}' in {struct_name}"),
            };
            elem_size * count
        } else {
            panic!("unsupported WGSL uniform field type '{ty}' in {struct_name}");
        };
    }
    bytes
}

#[test]
fn stocking_wgsl_and_renderer_bind_group_slots_match() {
    let wgsl = read_rel("src/shaders/stocking.wgsl");
    let renderer = read_rel("src/renderer.rs");

    let wgsl_groups = parse_wgsl_bindings(&wgsl);
    assert_eq!(
        wgsl_groups.get(&0).map(Vec::as_slice),
        Some(&[0, 1, 2, 3][..]),
        "unexpected @group(0) bindings in stocking.wgsl: {wgsl_groups:?}"
    );
    assert_eq!(
        wgsl_groups.get(&1).map(Vec::as_slice),
        Some(&[0, 1, 2, 3, 4, 5][..]),
        "unexpected @group(1) bindings in stocking.wgsl: {wgsl_groups:?}"
    );
    assert_eq!(
        wgsl_groups.len(),
        2,
        "unexpected extra bind groups in stocking.wgsl: {wgsl_groups:?}"
    );

    let bgl_group0 = parse_rust_bgl_bindings(&renderer, "reachin_bgl");
    let bgl_group1 = parse_rust_bgl_bindings(&renderer, "reachin_ext_bgl");

    assert_eq!(
        &bgl_group0,
        wgsl_groups.get(&0).unwrap(),
        "group 0 binding mismatch between reachin_bgl and stocking.wgsl"
    );
    assert_eq!(
        &bgl_group1,
        wgsl_groups.get(&1).unwrap(),
        "group 1 binding mismatch between reachin_ext_bgl and stocking.wgsl"
    );
}

#[test]
fn uniform_structs_are_16_byte_aligned_and_match_preview_rows() {
    let wgsl = read_rel("src/shaders/stocking.wgsl");
    let renderer = read_rel("src/renderer.rs");
    let bundle = read_rel("src/bundle.rs");

    let preview_rows = parse_preview_rows(&bundle);
    assert_eq!(preview_rows, 15, "stocking.wgsl groups array expects 15 vec4 rows");

    for struct_name in ["Uniforms", "SkinUniforms", "RenderExt"] {
        assert!(
            renderer.contains(&format!("struct {struct_name} {{")),
            "missing struct {struct_name} in renderer.rs"
        );
        let size = wgsl_uniform_size(&wgsl, struct_name);
        assert!(size > 0, "empty uniform struct {struct_name}");
        assert_eq!(
            size % 16,
            0,
            "uniform struct {struct_name} size {size} is not 16-byte aligned"
        );
    }
}
