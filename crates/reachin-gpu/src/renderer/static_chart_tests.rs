//! Bind-chart diagnostic against the CPU baker. The shared UV texture averages
//! overlapping legs; Studio's camera-dependent beauty and physical calibration
//! are deliberately outside this normalized material comparison.

use super::{StockingRenderer, Uniforms, tests::request_test_device};
use crate::ViewportState;
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};
use reachin_body::BodySource;
use reachin_core::{OpenPbrSurface, Recipe, strain::{Reference, Strain}};
use reachin_geometry::{GeneratedMesh, strain::{self, RestField}};
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

const SIZE: usize = 512;
const RECIPE: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const EXPECTED: &str = include_str!("../../../../validation/asset-v1/expected.json");
const SHADER: &str = crate::shaders::STOCKING_WGSL;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Hit {
    edge_x: [f32; 4],
    edge_y: [f32; 4],
    uv_edges: [f32; 4],
    metric: [f32; 4],
    stretch: f32,
    rest_stretch_proxy: f32,
    posed_area: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Sample {
    strain: [f32; 4],
    uv: [f32; 2],
    area_multiplier: f32,
    _pad: f32,
}

fn components(s: Strain) -> [f32; 4] {
    [s.hoop, s.axial, s.shear, s.area]
}

fn section(start: &str, end: &str) -> &'static str {
    let body = &SHADER[SHADER.find(start).expect(start)..];
    &body[..body.find(end).expect(end)]
}

fn probe_source() -> String {
    // Reuse the production chart transport, tension table and winding lookup,
    // not a separately maintained formula. The second entry selects the CPU
    // bake's UV footprint and incidence rather than Studio's beauty controls.
    let strain_code = section("    let measured = select(", "    let is_left_leg");
    let stretch_code = section("    let stretch = clamp(select(in.stretch", "    let is_backface");
    let tension_code = section("    var tension = smoothstep(0.8", "    var strand_mass");
    let opening_code = section("        var opening = stretch;", "        // The last mip");
    let winding_code = section(
        "            let f = clamp((sqrt(strain.w) - 0.75) * 4.0, 0.0, 8.0);",
        "            let cover_stretch",
    );
    format!(r#"
{SHADER}

struct Hit {{
    edge_x: vec4<f32>,
    edge_y: vec4<f32>,
    uv_edges: vec4<f32>,
    metric: vec4<f32>,
    stretch: f32,
    rest_stretch_proxy: f32,
    posed_area: f32,
    _pad: f32,
}}
struct Sample {{
    strain: vec4<f32>,
    uv: vec2<f32>,
    area_multiplier: f32,
    _pad: f32,
}}
@group(0) @binding(4) var<storage, read> hits: array<Hit>;
@group(0) @binding(5) var<storage, read_write> chart_out: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read> samples: array<Sample>;
@group(0) @binding(7) var<storage, read_write> knit_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn chart_probe(@builtin(global_invocation_id) id: vec3<u32>) {{
    if (id.x >= arrayLength(&hits)) {{ return; }}
    let in = hits[id.x];
    let raw = fabric_strain(in.edge_x.xyz, in.edge_y.xyz,
        in.uv_edges.xy * u.fabric.xy, in.uv_edges.zw * u.fabric.xy);
    let rest = raw;
    let pre_posed = false;
{strain_code}
{stretch_code}
    chart_out[3u*id.x] = raw;
    chart_out[3u*id.x+1u] = strain;
    chart_out[3u*id.x+2u] = vec4<f32>(stretch, smooth_area, select(0.0, 1.0, measured), 0.0);
}}

@compute @workgroup_size(64)
fn knit_probe(@builtin(global_invocation_id) id: vec3<u32>) {{
    if (id.x >= arrayLength(&samples)) {{ return; }}
    let probe = samples[id.x];
    let strain = vec4<f32>(probe.strain.xyz, probe.strain.w * probe.area_multiplier);
    let measured = true;
    let stretch = clamp(strain.w, 0.75, 2.8);
{tension_code}
{opening_code}
    let mean_cover = loaded_cell(vec2<f32>(0.5), layer, 0, 7.0, loop_load).a;
    var twist = vec4<f32>(0.0);
    if (u.winding[0].x > 0.0) {{
{winding_code}
    }}
    // Normalize the live material model to the CPU baker's normal-incidence,
    // integer mip and unfiltered grain. No skin, view bias, slip or postprocess.
    let footprint = max(u.fabric.z, u.fabric.w) / 512.0;
    let lod = clamp(round(log2(max(1.0, 128.0 * footprint))), 0.0, 7.0);
    let grain = yarn_grain(probe.uv, vec2<f32>(0.0)) * u.motif_dye.w;
    let cell = probe.uv * u.fabric.zw + vec2<f32>(0.32, -0.21) * grain;
    let surface = loaded_cell(cell, layer, 0, lod, loop_load);
    let optical = loaded_cell(cell, layer, 9, lod, loop_load);
    let cover_scale = (1.0 - exp(-twist.x / stretch)) / mean_cover;
    let coverage = min(1.0, surface.a * cover_scale);
    let mass = 4.0 * optical.z / max(0.01, coverage);
    let denier = u.base_color.w * (1.0 + 0.09 * grain);
    let tau = u.pbr_ext.y * denier * mass / pow(stretch, u.params_a.z);
    let alpha = (1.0 - exp(-tau)) * coverage;
    knit_out[2u*id.x] = vec4<f32>(coverage, alpha, clamp(opening, 0.75, 2.75), loop_load);
    knit_out[2u*id.x+1u] = vec4<f32>(bias, twist.x, stretch, mass);
}}
"#)
}

struct Contribution {
    pixel: usize,
    face: usize,
    side: bool,
    raw: [f32; 4],
    hit: Hit,
}

fn contributors(mesh: &GeneratedMesh, reference: Reference, pixels: &[[usize; 2]]) -> Vec<Contribution> {
    let metrics = strain::vertex_metrics(&mesh.vertices, &mesh.indices);
    let mut output = Vec::new();
    let edge = |n: f32| (n - 0.5).ceil() as i32;
    for (face, &tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let vs = tri.map(|i| &mesh.vertices[i as usize]);
        let uv = vs.map(|v| Vec2::from_array(v.uv));
        let positions = vs.map(|v| Vec3::from_array(v.position));
        let Some(raw) = strain::triangle(positions, uv, reference) else { continue };
        let points = uv.map(|v| Vec2::new(v.x, 1.0 - v.y) * SIZE as f32);
        let [p, q, r] = points;
        let det = (q - p).perp_dot(r - p);
        let metric = tri.map(|i| Vec4::from_array(metrics[i as usize]));
        for (pixel, &[x, y]) in pixels.iter().enumerate() {
            let row = y as f32 + 0.5;
            let mut start = i32::MAX;
            let mut end = i32::MIN;
            // Same half-open scanline ownership as RestField, including U wrap.
            for i in 0..3 {
                let a = points[i];
                let b = points[(i + 1) % 3];
                if (a.y > row) != (b.y > row) {
                    let cross = edge(a.x + (b.x - a.x) * ((row - a.y) / (b.y - a.y)));
                    start = start.min(cross);
                    end = end.max(cross);
                }
            }
            for column in (start..end).filter(|c| c.rem_euclid(SIZE as i32) == x as i32) {
                let v = Vec2::new(column as f32 + 0.5, row) - p;
                let a = v.perp_dot(r - p) / det;
                let b = (q - p).perp_dot(v) / det;
                let m = metric[0] + a * (metric[1] - metric[0]) + b * (metric[2] - metric[0]);
                let stretch = vs[0].stretch + a * (vs[1].stretch - vs[0].stretch)
                    + b * (vs[2].stretch - vs[0].stretch);
                let ax = uv[1] - uv[0];
                let ay = uv[2] - uv[0];
                output.push(Contribution {
                    pixel,
                    face,
                    side: positions.iter().all(|v| v.x >= 0.0),
                    raw: components(raw),
                    hit: Hit {
                        edge_x: (positions[1] - positions[0]).extend(0.0).to_array(),
                        edge_y: (positions[2] - positions[0]).extend(0.0).to_array(),
                        uv_edges: [ax.x, ax.y, ay.x, ay.y],
                        metric: m.to_array(),
                        stretch,
                        rest_stretch_proxy: stretch,
                        posed_area: m.w,
                        _pad: 0.0,
                    },
                });
            }
        }
    }
    output
}

#[allow(clippy::too_many_arguments)]
fn dispatch<T: Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    module: &wgpu::ShaderModule,
    entry: &str,
    uniforms: &wgpu::Buffer,
    input: &[T],
    input_binding: u32,
    output_binding: u32,
    rows: u64,
    knit: Option<(&wgpu::TextureView, &wgpu::Sampler)>,
) -> Vec<[f32; 4]> {
    assert!(!input.is_empty());
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry), layout: None, module, entry_point: Some(entry),
        compilation_options: Default::default(), cache: None,
    });
    let input_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(entry), contents: bytemuck::cast_slice(input), usage: wgpu::BufferUsages::STORAGE,
    });
    let bytes = rows * input.len() as u64 * 16;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(entry), size: bytes, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(entry), size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
        wgpu::BindGroupEntry { binding: input_binding, resource: input_buffer.as_entire_binding() },
        wgpu::BindGroupEntry { binding: output_binding, resource: output.as_entire_binding() },
    ];
    if let Some((view, sampler)) = knit {
        entries.push(wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(view) });
        entries.push(wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) });
    }
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(entry), layout: &pipeline.get_bind_group_layout(0), entries: &entries,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((input.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, bytes);
    let submission = queue.submit([encoder.finish()]);
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission), timeout: Some(std::time::Duration::from_secs(60)),
    }).unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap();
    let mapping = slice.get_mapped_range().unwrap();
    let data: Vec<[f32; 4]> = bytemuck::cast_slice(&mapping).to_vec();
    drop(mapping);
    read.unmap();
    assert!(data.iter().flatten().all(|v| v.is_finite()), "{entry}: non-finite readback");
    data
}

fn close(actual: [f32; 4], expected: [f32; 4], limit: f32) -> f32 {
    let mut max_error: f32 = 0.0;
    for (a, b) in actual.into_iter().zip(expected) {
        let error = (a - b).abs();
        max_error = max_error.max(error);
        assert!(a.is_finite() && b.is_finite() && error <= limit * (1.0 + b.abs()),
            "{actual:?} != {expected:?}, limit {limit}");
    }
    max_error
}

#[test]
fn static_frozen_chart_and_knit_match_the_cpu_bake() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
            "Static chart diagnostic requires a wgpu adapter");
        eprintln!("No adapter; static chart GPU validation skipped");
        return;
    };
    let recipe = Recipe::from_json(RECIPE).unwrap();
    let expected: serde_json::Value = serde_json::from_str(EXPECTED).unwrap();
    assert_eq!(recipe.export.macro_resolution, SIZE as u32);
    let source = BodySource::from_recipe(&recipe).unwrap();
    let state = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
    let mut renderer = StockingRenderer::new(state);
    let assets = renderer.build_assets(&recipe, &source, 0).unwrap();
    let mesh = &assets.lod0;
    assert_eq!(mesh.indices.len() / 3, expected["triangles"].as_u64().unwrap() as usize);
    let reference = Reference::from_recipe(&recipe).unwrap();
    let field = RestField::new(mesh, reference, SIZE as u32);
    // Valid chart pixels must not depend on the old scalar. This deliberately
    // doesn't reconstruct the exporter's fallback in holes or static overlays.
    let bake = |legacy| reachin_textile::baker::bake_with_field(
        &recipe, |_| legacy, |y, row| field.row(y, row), true,
    ).unwrap();
    let (maps, optics) = bake(1.05);
    let (control_maps, control_optics) = bake(2.40);
    let optics = optics.unwrap();
    let control_optics = control_optics.unwrap();
    let mut pixels = Vec::new();
    for anchor in expected["samples"].as_array().unwrap() {
        let corner = anchor["corner"].as_u64().unwrap() as usize;
        let v = &mesh.vertices[mesh.indices[corner] as usize];
        let p: [f32; 3] = serde_json::from_value(anchor["position_m"].clone()).unwrap();
        let uv: [f32; 2] = serde_json::from_value(anchor["uv"].clone()).unwrap();
        close([v.position[0], v.position[1], v.position[2], 0.0], [p[0], p[1], p[2], 0.0], 1e-5);
        close([v.uv[0], 1.0 - v.uv[1], 0.0, 0.0], [uv[0], uv[1], 0.0, 0.0], 1e-5);
        let rgb: [u8; 3] = serde_json::from_value(anchor["optics_rgb8"].clone()).unwrap();
        if rgb[0] == 0 || rgb[2] != 0 { continue; }
        let xy: [usize; 2] = serde_json::from_value(anchor["pixel"].clone()).unwrap();
        let i = xy[1] * SIZE + xy[0];
        assert!(optics.pixels_rgb[3*i..3*i+3].iter().zip(rgb).all(|(a,b)| a.abs_diff(b) <= 1));
        assert!(maps.base_color.pixels[4*i+3].abs_diff(anchor["alpha8"].as_u64().unwrap() as u8) <= 1);
        if !pixels.contains(&xy) { pixels.push(xy); }
    }
    assert_eq!(pixels.len(), 3, "three frozen dynamic calf/knee/thigh anchors");
    let anchors = pixels.clone();
    for [x, y] in anchors {
        for [dx, dy] in [[-2, -2], [2, -2], [-2, 2], [2, 2]] {
            let xy = [(x as i32 + dx) as usize, (y as i32 + dy) as usize];
            let i = xy[1] * SIZE + xy[0];
            let rgb = &optics.pixels_rgb[3*i..3*i+3];
            if rgb[0] > 0 && rgb[2] == 0 { pixels.push(xy); }
        }
    }
    let hits = contributors(mesh, reference, &pixels);
    let mut rows = vec![Strain::default(); SIZE];
    let cpu: Vec<_> = pixels.iter().map(|&[x,y]| {
        field.row(y, &mut rows);
        let s = rows[x];
        assert!(s.area.is_finite() && s.area > 0.0);
        let i = y * SIZE + x;
        assert_eq!(&optics.pixels_rgb[3*i..3*i+3], &control_optics.pixels_rgb[3*i..3*i+3]);
        assert_eq!(maps.base_color.pixels[4*i+3], control_maps.base_color.pixels[4*i+3]);
        s
    }).collect();

    let pbr = OpenPbrSurface::from_recipe(&recipe);
    let mut u = Uniforms::zeroed();
    u.fabric = [reference.metres[0], reference.metres[1], reference.frequency[0], reference.frequency[1]];
    u.loads = recipe.industrial.effective_tension_profile().unwrap().table().unwrap().0;
    u.winding = reachin_core::covered::Table::from_spec(&recipe.industrial).0;
    u.base_color[3] = pbr.stocking_ext.denier;
    u.params_a[2] = recipe.textile.stretch_power;
    u.pbr_ext[1] = pbr.stocking_ext.absorption_k;
    u.motif_dye[3] = recipe.textile.yarn_variation;
    let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("static_chart_uniform"), contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::UNIFORM,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("static_chart_probe"), source: wgpu::ShaderSource::Wgsl(probe_source().into()),
    });
    let inputs: Vec<_> = hits.iter().map(|h| h.hit).collect();
    let gpu = dispatch(&device, &queue, &module, "chart_probe", &uniforms, &inputs, 4, 5, 3, None);
    let legacy: Vec<_> = inputs.iter().map(|hit| Hit { stretch: 2.4, rest_stretch_proxy: 2.4, ..*hit }).collect();
    let repeat = dispatch(&device, &queue, &module, "chart_probe", &uniforms, &legacy, 4, 5, 3, None);
    let mut averages = vec![Vec4::ZERO; pixels.len()];
    let mut counts = vec![0u32; pixels.len()];
    let mut sides = vec![[0u32;2]; pixels.len()];
    let mut raw_error: f32 = 0.0;
    for (i, h) in hits.iter().enumerate() {
        raw_error = raw_error.max(close(gpu[3*i], h.raw, 2e-4));
        assert_eq!(gpu[3*i+2][2], 1.0, "valid face {} entered fallback", h.face);
        close(gpu[3*i+1], repeat[3*i+1], 1e-6);
        assert_eq!(gpu[3*i+2][0], repeat[3*i+2][0]);
        let k = h.pixel;
        counts[k] += 1;
        sides[k][h.side as usize] += 1;
        let measured = Vec4::from_array(gpu[3*i+1]);
        let average = &mut averages[k];
        *average += (measured - *average) / counts[k] as f32;
    }
    assert!(sides.iter().all(|s| s[0] > 0 && s[1] > 0), "overlap must cover both legs: {sides:?}");
    let mut average_error: f32 = 0.0;
    let samples: Vec<_> = averages.iter().zip(cpu.iter()).zip(pixels.iter()).map(|((avg, c), &[x,y])| {
        average_error = average_error.max(close(avg.to_array(), components(*c), 3e-4));
        Sample { strain: avg.to_array(), uv: [(x as f32+0.5)/SIZE as f32, 1.0-(y as f32+0.5)/SIZE as f32],
            area_multiplier: 1.0, _pad: 0.0 }
    }).collect();

    let view = StockingRenderer::upload_knit_atlas(&device, &queue);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("static_chart_knit_sampler"),
        address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default()
    });
    let result = dispatch(&device, &queue, &module, "knit_probe", &uniforms, &samples, 6, 7, 2, Some((&view,&sampler)));
    let mutant: Vec<_> = samples.iter().map(|s| Sample { area_multiplier: 2.4, ..*s }).collect();
    let double = dispatch(&device, &queue, &module, "knit_probe", &uniforms, &mutant, 6, 7, 2, Some((&view,&sampler)));
    let codes = |data: [f32;4]| {
        assert!((0.0..=1.0).contains(&data[0]) && (0.0..=data[0] + 1e-5).contains(&data[1]));
        [data[0], data[0]-data[1], data[1]].map(|v| (v.clamp(0.0,1.0)*255.0).round() as u8)
    };
    let mut max_codes = 0u8;
    let mut caught = 0;
    for (i, &[x,y]) in pixels.iter().enumerate() {
        let p = y*SIZE+x;
        let rgb = &optics.pixels_rgb[3*p..3*p+3];
        let expected = [rgb[0], rgb[1], maps.base_color.pixels[4*p+3]];
        let actual = codes(result[2*i]);
        let mutant = codes(double[2*i]);
        let error = actual.into_iter().zip(expected).map(|(a,b)| a.abs_diff(b)).max().unwrap();
        max_codes = max_codes.max(error);
        assert!(error <= 2, "frozen {x},{y}: actual {actual:?} vs CPU {expected:?}");
        if mutant.into_iter().zip(expected).any(|(a,b)| a.abs_diff(b) > 2) { caught += 1; }
        eprintln!("Static chart ({x},{y}) uv={:?} faces={} sides={:?} CPU_strain={:?} GPU_strain={:?} opening={:.5} load={:.5} CPU={expected:?} GPU={actual:?} twin stretch={mutant:?}",
            samples[i].uv, counts[i], sides[i], components(cpu[i]), samples[i].strain, result[2*i][2], result[2*i][3]);
    }
    assert!(caught > 0, "duplicate application of legacy stretch was not caught");
    eprintln!("STATIC_CHART_PASS tris={} raw_vertices={} reference={:?} samples={} contributions={} raw_error={raw_error:.8} averaged_error={average_error:.8} max_code_error={max_codes} duplicated_stretch_caught={caught}",
        mesh.indices.len()/3, mesh.vertices.len(), reference, pixels.len(), hits.len());
}


/// Compare the actual production WGSL cuff motif and material helpers with the
/// CPU bake's design-plane inputs, not a separately authored shader formula.
#[test]
fn welt_design_plane_matches_cpu_bake_inputs() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none());
        return;
    };
    let mut inputs = Vec::<[f32; 8]>::new();
    for (end, height) in [(0.78, 0.065), (0.62, 0.09), (0.91, 0.035)] {
        for size in [256.0, 1024.0] {
            for x in 0..32 {
                for row in [-1, 0, 1, 4, 9, 14, 16, 17] {
                    let t = row as f32 / 16.0;
                    let u = x as f32 / 31.0;
                    let denier = [20.0, 65.0, 180.0][x % 3];
                    inputs.push([u, end - height * t, end, height,
                        1.0 / size, 1.0 / size, 0.12 + 0.8 * u, denier]);
                }
            }
        }
    }
    let source = format!("{SHADER}\n{}", r#"
struct WeltProbeInput { coords: vec4<f32>, inputs: vec4<f32> }
struct WeltProbeOutput { motif: vec4<f32>, lace: vec4<f32>, solid: vec4<f32> }
@group(0) @binding(4) var<storage, read> probes: array<WeltProbeInput>;
@group(0) @binding(5) var<storage, read_write> results: array<WeltProbeOutput>;
@compute @workgroup_size(64)
fn welt_probe(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&probes)) { return; }
    let p = probes[i];
    let m = eval_lace(p.coords.x, p.coords.y, p.coords.z, p.coords.w, p.inputs.xy);
    let lace = lace_welt_material(p.inputs.z, p.inputs.w, m);
    let t = (p.coords.z - p.coords.y) / max(p.coords.w, 0.001);
    let solid = solid_welt_material(p.inputs.z, p.inputs.w, t);
    results[i] = WeltProbeOutput(vec4<f32>(m, 0.0), vec4<f32>(lace, 0.0), vec4<f32>(solid, 0.0));
}
"#);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production welt design plane"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None, layout: None, module: &shader, entry_point: Some("welt_probe"),
        compilation_options: Default::default(), cache: None,
    });
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None, contents: bytemuck::cast_slice(&inputs), usage: wgpu::BufferUsages::STORAGE,
    });
    let size = (inputs.len() * 48) as u64;
    let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor {
        label: None, size, usage, mapped_at_creation: false,
    });
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None, layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 4, resource: input.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: output.as_entire_binding() },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups((inputs.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
    queue.submit(Some(encoder.finish()));
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let rows: &[[f32; 12]] = bytemuck::cast_slice(&bytes);
    assert_eq!(rows.len(), inputs.len());
    let mut max_error = 0.0_f32;
    for (p, row) in inputs.iter().zip(rows) {
        let m = reachin_textile::welt::lace_sample(p[0], p[1], p[2], p[3], [p[4], p[5]]);
        let lace = reachin_textile::welt::lace_material(p[6], p[7], m);
        let solid = reachin_textile::welt::solid_material(p[6], p[7], (p[2] - p[1]) / p[3]);
        for (expected, actual) in [m, lace, solid].iter().zip(row.as_chunks::<4>().0.iter()) {
            for (i, (&expected, &actual)) in expected.iter().zip(actual).enumerate() {
                let error = (expected - actual).abs();
                max_error = max_error.max(error);
                // Denier has a 180x scale; remaining channels are unit range.
                let tolerance = if i == 1 && expected > 1.0 { 0.08 } else { 0.0007 };
                assert!(error <= tolerance, "input={p:?} expected={expected} actual={actual}");
            }
        }
    }
    eprintln!("welt shader/baker design plane: {} probes, max absolute channel delta {max_error}", rows.len());
}
