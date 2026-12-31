//! CPU-only source contract for the known stocking WGSL/Rust bindings and
//! uniform declarations. This is not a general WGSL/Rust parser or a GPU
//! pipeline validation. The companion renderer unit test checks the compiled
//! Rust offsets and sizes; existing device tests still exercise real shaders.

#[derive(Clone, Copy)]
enum Shape {
    Float4,
    Uint4,
    Matrix4,
    Float4Array(usize),
    Matrix4Array(usize),
    Preview,
}

const PREVIEW_ROWS: usize = 15;

impl Shape {
    fn rust(self) -> String {
        match self {
            Self::Float4 => "[f32;4]".into(),
            Self::Uint4 => "[u32;4]".into(),
            Self::Matrix4 => "[[f32;4];4]".into(),
            Self::Float4Array(n) => format!("[[f32;4];{n}]"),
            Self::Matrix4Array(n) => format!("[[[f32;4];4];{n}]"),
            Self::Preview => "crate::bundle::Preview".into(),
        }
    }

    fn wgsl(self) -> String {
        match self {
            Self::Float4 => "vec4<f32>".into(),
            Self::Uint4 => "vec4<u32>".into(),
            Self::Matrix4 => "mat4x4<f32>".into(),
            Self::Float4Array(n) => format!("array<vec4<f32>,{n}>"),
            Self::Matrix4Array(n) => format!("array<mat4x4<f32>,{n}>"),
            Self::Preview => format!("array<vec4<f32>,{PREVIEW_ROWS}>"),
        }
    }

    // In this deliberately limited set, every WGSL member alignment and
    // array stride is a multiple of 16 bytes. No internal padding is needed.
    fn bytes(self) -> usize {
        match self {
            Self::Float4 | Self::Uint4 => 16,
            Self::Matrix4 => 64,
            Self::Float4Array(n) => 16 * n,
            Self::Matrix4Array(n) => 64 * n,
            Self::Preview => 16 * PREVIEW_ROWS,
        }
    }
}

use Shape::*;

const UNIFORMS: &[(&str, Shape)] = &[
    ("view_proj", Matrix4),
    ("camera_pos", Float4),
    ("base_color", Float4),
    ("skin_color", Float4),
    ("params_a", Float4),
    ("params_b", Float4),
    ("params_c", Float4),
    ("top_dye", Float4),
    ("motif_dye", Float4),
    ("pbr_spec", Float4),
    ("pbr_coat", Float4),
    ("pbr_fuzz", Float4),
    ("pbr_ext", Float4),
    ("flags", Uint4),
    ("extra_flags", Uint4),
    ("fabric", Float4),
    ("winding", Float4Array(9)),
    ("loads", Float4Array(65)),
    ("pbr_controls", Float4),
    ("groups", Preview),
    ("highlight", Float4),
];

const SKIN_UNIFORMS: &[(&str, Shape)] = &[
    ("joints", Matrix4Array(16)),
    ("feet_xz", Float4),
    ("joint_flex", Float4),
    ("mannequin_flags", Uint4),
    ("ankle_flex", Float4),
    ("leg_joints", Float4Array(6)),
    ("knit_bands", Float4Array(6)),
];

const RENDER_EXT: &[(&str, Shape)] = &[
    ("light_view_proj", Matrix4),
    ("viewport_size", Float4),
    ("fx_params", Float4),
    ("shadow_params", Float4),
];

// Ignore line/block comments and formatting in the currently supported
// declarations. Preserve normal quoted strings (e.g. Rust layout labels).
fn compact(source: &str) -> String {
    let mut chars = source.chars().peekable();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            let _ = chars.by_ref().find(|ch| *ch == '\n');
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut depth = 1;
            while depth > 0 {
                match (chars.next(), chars.peek()) {
                    (Some('/'), Some('*')) => {
                        chars.next();
                        depth += 1;
                    }
                    (Some('*'), Some('/')) => {
                        chars.next();
                        depth -= 1;
                    }
                    (None, _) => panic!("unterminated block comment"),
                    _ => {}
                }
            }
        } else if c == '"' {
            result.push(c);
            while let Some(ch) = chars.next() {
                result.push(ch);
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        result.push(escaped);
                    }
                } else if ch == '"' {
                    break;
                }
            }
        } else if !c.is_whitespace() {
            result.push(c);
        }
    }
    result
}

fn after_unique<'a>(source: &'a str, marker: &str) -> Result<&'a str, String> {
    let mut found = source.match_indices(marker);
    let (start, _) = found
        .next()
        .ok_or_else(|| format!("missing contract marker {marker}"))?;
    if found.next().is_some() {
        return Err(format!("duplicate contract marker {marker}"));
    }
    Ok(&source[start + marker.len()..])
}

fn require_unique(source: &str, marker: &str) -> Result<(), String> {
    after_unique(source, marker).map(|_| ())
}

fn between<'a>(source: &'a str, start: &str, end: &str) -> Result<&'a str, String> {
    after_unique(source, start)?
        .split_once(end)
        .map(|(body, _)| body)
        .ok_or_else(|| format!("unterminated contract marker {start}"))
}

fn exact(actual: &str, expected: &str, where_: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{where_}: expected {expected}; actual {actual}"))
    }
}

fn check_layout(wgsl: &str, renderer: &str, bundle: &str) -> Result<(), String> {
    require_unique(
        bundle,
        &format!("pubconstPREVIEW_ROWS:usize={PREVIEW_ROWS};"),
    )?;
    require_unique(bundle, "pubtypePreview=[[f32;4];PREVIEW_ROWS];")?;

    for (name, fields, bytes) in [
        ("Uniforms", UNIFORMS, 1760),
        ("SkinUniforms", SKIN_UNIFORMS, 1280),
        ("RenderExt", RENDER_EXT, 112),
    ] {
        let expected_wgsl: String = fields
            .iter()
            .map(|(name, shape)| format!("{name}:{},", shape.wgsl()))
            .collect();
        let expected_rust: String = fields
            .iter()
            .map(|(name, shape)| format!("pub(super){name}:{},", shape.rust()))
            .collect();
        exact(
            between(wgsl, &format!("struct{name}{{"), "};")?,
            &expected_wgsl,
            &format!("WGSL {name} ordered fields/types"),
        )?;
        exact(
            between(
                renderer,
                &format!("#[repr(C)]#[derive(Debug,Clone,Copy,Pod,Zeroable)]pub(super)struct{name}{{"),
                "}",
            )?,
            &expected_rust,
            &format!("Rust repr(C) {name} ordered fields/types"),
        )?;
        let size: usize = fields.iter().map(|(_, shape)| shape.bytes()).sum();
        if size != bytes {
            return Err(format!("{name}: expected {bytes} bytes, got {size}"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum BindingKind {
    Uniform(&'static str),
    FloatTexture2d,
    FloatTexture2dArray,
    DepthTexture2d,
    FilteringSampler,
    ComparisonSampler,
}

impl BindingKind {
    fn wgsl(self, name: &str) -> String {
        match self {
            Self::Uniform(ty) => format!("var<uniform>{name}:{ty};"),
            Self::FloatTexture2d => format!("var{name}:texture_2d<f32>;"),
            Self::FloatTexture2dArray => format!("var{name}:texture_2d_array<f32>;"),
            Self::DepthTexture2d => format!("var{name}:texture_depth_2d;"),
            Self::FilteringSampler => format!("var{name}:sampler;"),
            Self::ComparisonSampler => format!("var{name}:sampler_comparison;"),
        }
    }

    fn rust(self) -> String {
        match self {
            Self::Uniform(_) => "wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:None,}".into(),
            Self::FilteringSampler => "wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)".into(),
            Self::ComparisonSampler => "wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)".into(),
            texture => {
                let (sample_type, dimension) = match texture {
                    Self::FloatTexture2d => ("Float{filterable:true}", "D2"),
                    Self::FloatTexture2dArray => ("Float{filterable:true}", "D2Array"),
                    Self::DepthTexture2d => ("Depth", "D2"),
                    _ => unreachable!(),
                };
                format!("wgpu::BindingType::Texture{{sample_type:wgpu::TextureSampleType::{sample_type},view_dimension:wgpu::TextureViewDimension::{dimension},multisampled:false,}}")
            }
        }
    }

    fn visibility(self) -> &'static str {
        match self {
            Self::Uniform(_) => "VERTEX_FRAGMENT",
            _ => "FRAGMENT",
        }
    }
}

use BindingKind::*;

const GROUP0: &[(&str, BindingKind)] = &[
    ("u", Uniform("Uniforms")),
    ("skin", Uniform("SkinUniforms")),
    ("knit_cells", FloatTexture2dArray),
    ("knit_filter", FilteringSampler),
];

const GROUP1: &[(&str, BindingKind)] = &[
    ("shadow_map", DepthTexture2d),
    ("shadow_sampler", ComparisonSampler),
    ("scene_bg", FloatTexture2d),
    ("env_map", FloatTexture2d),
    ("env_sampler", FilteringSampler),
    ("ext", Uniform("RenderExt")),
];

fn check_bindings(wgsl: &str, renderer: &str) -> Result<(), String> {
    let count = GROUP0.len() + GROUP1.len();
    if wgsl.matches("@group(").count() != count || wgsl.matches("@binding(").count() != count {
        return Err("unexpected number of WGSL resource declarations".into());
    }

    for (group, label, entries) in [(0, "reachin_bgl", GROUP0), (1, "reachin_ext_bgl", GROUP1)] {
        let mut expected_rust = String::new();
        for (slot, (name, kind)) in entries.iter().enumerate() {
            require_unique(
                wgsl,
                &format!("@group({group})@binding({slot}){}", kind.wgsl(name)),
            )?;
            expected_rust.push_str(&format!(
                "wgpu::BindGroupLayoutEntry{{binding:{slot},visibility:wgpu::ShaderStages::{},ty:{},count:None,}},",
                kind.visibility(),
                kind.rust()
            ));
        }
        exact(
            between(
                renderer,
                &format!("label:Some(\"{label}\"),entries:&["),
                "],",
            )?,
            &expected_rust,
            label,
        )?;
    }

    require_unique(
        renderer,
        "label:Some(\"reachin_pipe_layout\"),bind_group_layouts:&[Some(bgl),Some(ext_bgl)],",
    )?;

    // Verify the known assignments from group slots to resource names too,
    // not just the compatibility of their descriptor types.
    for (layout, resources) in [
        (
            "&bgl",
            &[
                "uniform.as_entire_binding()",
                "skin_uniform.as_entire_binding()",
                "wgpu::BindingResource::TextureView(&knit_view)",
                "wgpu::BindingResource::Sampler(&knit_sampler)",
            ][..],
        ),
        (
            "ext_bgl",
            &[
                "wgpu::BindingResource::TextureView(sh_view)",
                "wgpu::BindingResource::Sampler(shadow_sampler)",
                "wgpu::BindingResource::TextureView(&scene_bg_view)",
                "wgpu::BindingResource::TextureView(env_view)",
                "wgpu::BindingResource::Sampler(env_sampler)",
                "buf.as_entire_binding()",
            ][..],
        ),
    ] {
        let expected: String = resources
            .iter()
            .enumerate()
            .map(|(slot, resource)| {
                format!("wgpu::BindGroupEntry{{binding:{slot},resource:{resource},}},")
            })
            .collect();
        exact(
            between(
                renderer,
                &format!("label:Some(label),layout:{layout},entries:&["),
                "],",
            )?,
            &expected,
            &format!("{layout} bound resources"),
        )?;
    }
    for (init, ty) in [
        ("init_u", "Uniforms"),
        ("init_skin", "SkinUniforms"),
        ("init_ext", "RenderExt"),
    ] {
        require_unique(renderer, &format!("let{init}={ty}{{"))?;
    }
    for (buffer, init) in [
        ("body_uniform", "init_u"),
        ("stocking_uniform", "init_u"),
        ("stocking_hdr_uniform", "init_u"),
        ("skin_uniform", "init_skin"),
        ("ext_uniform", "init_ext"),
        ("ext_uniform_back", "init_ext"),
    ] {
        require_unique(
            renderer,
            &format!(
                "let{buffer}=device.create_buffer_init(&wgpu::util::BufferInitDescriptor{{label:Some(\"reachin_{buffer}\"),contents:bytemuck::bytes_of(&{init}),"
            ),
        )?;
    }
    for group in ["body", "stocking", "stocking_hdr"] {
        require_unique(
            renderer,
            &format!("make_group(\"reachin_{group}_bg\",&{group}_uniform)"),
        )?;
    }
    for call in [
        "make_ext_bg(\"reachin_ext_bg\",shadow_view,ext_uniform)",
        "make_ext_bg(\"reachin_ext_bg_back\",shadow_view,ext_uniform_back)",
        "make_ext_bg(\"reachin_ext_bg_shadow\",shadow_dummy_view,ext_uniform)",
    ] {
        require_unique(renderer, call)?;
    }
    Ok(())
}

fn sources() -> (String, String, String) {
    (
        compact(reachin_gpu::STOCKING_WGSL),
        compact(&format!(
            "{}\n{}\n{}\n{}",
            include_str!("../src/renderer/types.rs"),
            include_str!("../src/renderer/prepare.rs"),
            include_str!("../src/renderer/pipelines.rs"),
            include_str!("../src/renderer/resources.rs")
        )),
        compact(include_str!("../src/bundle.rs")),
    )
}

fn mutate_once(source: &str, before: &str, after: &str) -> String {
    assert_eq!(
        source.matches(before).count(),
        1,
        "mutation marker {before}"
    );
    source.replacen(before, after, 1)
}

#[test]
fn stocking_wgsl_and_renderer_bind_group_slots_match() {
    let (wgsl, renderer, _) = sources();
    check_bindings(&wgsl, &renderer).unwrap();
}

#[test]
fn stocking_uniforms_match_exact_order_types_and_sizes() {
    let (wgsl, renderer, bundle) = sources();
    check_layout(&wgsl, &renderer, &bundle).unwrap();
}

#[test]
fn uniform_contract_rejects_array_type_order_and_alias_drift() {
    let (wgsl, renderer, bundle) = sources();
    check_layout(&wgsl, &renderer, &bundle).unwrap();
    for (before, after) in [
        ("groups:array<vec4<f32>,15>,", "groups:array<vec4<f32>,16>,"),
        (
            "pbr_spec:vec4<f32>,pbr_coat:vec4<f32>,",
            "pbr_coat:vec4<f32>,pbr_spec:vec4<f32>,",
        ),
        ("mannequin_flags:vec4<u32>,", "mannequin_flags:vec4<f32>,"),
    ] {
        assert!(
            check_layout(&mutate_once(&wgsl, before, after), &renderer, &bundle).is_err(),
            "accepted WGSL mutation {before}"
        );
    }
    for (before, after) in [
        (
            "pub(super)pbr_spec:[f32;4],pub(super)pbr_coat:[f32;4],",
            "pub(super)pbr_coat:[f32;4],pub(super)pbr_spec:[f32;4],",
        ),
        (
            "pub(super)mannequin_flags:[u32;4],",
            "pub(super)mannequin_flags:[f32;4],",
        ),
        (
            "#[repr(C)]#[derive(Debug,Clone,Copy,Pod,Zeroable)]pub(super)structRenderExt{",
            "#[derive(Debug,Clone,Copy,Pod,Zeroable)]pub(super)structRenderExt{",
        ),
    ] {
        assert!(
            check_layout(&wgsl, &mutate_once(&renderer, before, after), &bundle).is_err(),
            "accepted Rust mutation {before}"
        );
    }
    for (before, after) in [
        (
            "pubconstPREVIEW_ROWS:usize=15;",
            "pubconstPREVIEW_ROWS:usize=16;",
        ),
        (
            "pubtypePreview=[[f32;4];PREVIEW_ROWS];",
            "pubtypePreview=[[u32;4];PREVIEW_ROWS];",
        ),
    ] {
        assert!(
            check_layout(&wgsl, &renderer, &mutate_once(&bundle, before, after)).is_err(),
            "accepted Preview mutation {before}"
        );
    }
}

#[test]
fn binding_contract_rejects_slot_type_resource_and_group_order_drift() {
    let (wgsl, renderer, _) = sources();
    check_bindings(&wgsl, &renderer).unwrap();
    for (before, after) in [
        (
            "@group(0)@binding(1)var<uniform>skin:SkinUniforms;",
            "@group(0)@binding(0)var<uniform>skin:SkinUniforms;",
        ),
        (
            "@group(0)@binding(0)var<uniform>u:Uniforms;",
            "@group(0)@binding(0)var<uniform>u:SkinUniforms;",
        ),
    ] {
        assert!(
            check_bindings(&mutate_once(&wgsl, before, after), &renderer).is_err(),
            "accepted WGSL mutation {before}"
        );
    }
    for (before, after) in [
        (
            "view_dimension:wgpu::TextureViewDimension::D2Array,",
            "view_dimension:wgpu::TextureViewDimension::D2,",
        ),
        (
            "binding:1,resource:skin_uniform.as_entire_binding(),",
            "binding:1,resource:uniform.as_entire_binding(),",
        ),
        (
            "label:Some(\"reachin_body_uniform\"),contents:bytemuck::bytes_of(&init_u),",
            "label:Some(\"reachin_body_uniform\"),contents:bytemuck::bytes_of(&init_skin),",
        ),
        (
            "bind_group_layouts:&[Some(bgl),Some(ext_bgl)],",
            "bind_group_layouts:&[Some(ext_bgl),Some(bgl)],",
        ),
        (
            "label:Some(\"reachin_bgl\"),entries:&[wgpu::BindGroupLayoutEntry{binding:0,",
            "label:Some(\"reachin_bgl\"),entries:&[wgpu::BindGroupLayoutEntry{binding:1,",
        ),
    ] {
        assert!(
            check_bindings(&wgsl, &mutate_once(&renderer, before, after)).is_err(),
            "accepted renderer mutation {before}"
        );
    }
}
