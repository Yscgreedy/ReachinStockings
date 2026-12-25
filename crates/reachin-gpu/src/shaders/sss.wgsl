struct SssUniforms {
    params: vec4<f32>, // x = inv_w, y = inv_h, z = world_radius_m, w = strength
};

@group(0) @binding(0) var src_hdr: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var<uniform> sss: SssUniforms;

struct FsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> FsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: FsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn linearize_depth(d: f32) -> f32 {
    let near = 0.015;
    let far = 25.0;
    return (near * far) / max(far - d * (far - near), 1e-4);
}

fn hash12(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Separable-free 12-tap Vogel-disk RGB screen-space subsurface diffusion for warm skin.
// Red scatters farthest, green moderately, blue tightly; depth + chroma guards prevent
// any bleed onto backdrops, floors, or across leg silhouettes.
@fragment
fn fs_skin_sss(in: FsOut) -> @location(0) vec4<f32> {
    let dims_i = vec2<i32>(textureDimensions(src_hdr));
    let max_px = dims_i - vec2<i32>(1);
    let px = clamp(vec2<i32>(in.clip_pos.xy), vec2<i32>(0), max_px);
    let center = textureLoad(src_hdr, px, 0);
    let strength = sss.params.w;
    if (strength <= 0.001) {
        return center;
    }

    let center_z = linearize_depth(textureLoad(depth_tex, px, 0));
    // Skip backdrop/far floor and non-warm pixels (white/grey/cobalt cyclorama & pedestal).
    if (center_z >= 4.5 || center.r < 0.015 || center.r <= center.b * 1.02) {
        return center;
    }

    let dims = vec2<f32>(dims_i);
    let radius_px = clamp((sss.params.z / max(center_z * 0.728, 0.10)) * dims.y, 1.2, 14.0);
    let center_l = luma(center.rgb);
    let ang0 = hash12(floor(in.clip_pos.xy)) * 6.2831853;
    let ca0 = cos(ang0);
    let sa0 = sin(ang0);

    var acc = center.rgb;
    var w_sum = vec3<f32>(1.0);
    for (var i = 0u; i < 12u; i = i + 1u) {
        let r = sqrt((f32(i) + 0.5) / 12.0);
        let theta = f32(i) * 2.39996323;
        let d = vec2<f32>(cos(theta), sin(theta));
        let rot = vec2<f32>(d.x * ca0 - d.y * sa0, d.x * sa0 + d.y * ca0);
        let s_px = clamp(vec2<i32>(in.clip_pos.xy + rot * (r * radius_px)), vec2<i32>(0), max_px);
        let s = textureLoad(src_hdr, s_px, 0).rgb;
        if (s.r <= s.b * 1.01) {
            continue;
        }
        let s_z = linearize_depth(textureLoad(depth_tex, s_px, 0));
        let dz = (s_z - center_z) / 0.010;
        let depth_w = exp(-dz * dz);
        let s_l = luma(s);
        let spec_w = 1.0 / (1.0 + max(s_l - center_l, 0.0) * 3.0);

        let r2 = r * r;
        let w_rgb = vec3<f32>(
            exp(-r2 / (1.00 * 1.00)),
            exp(-r2 / (0.42 * 0.42)),
            exp(-r2 / (0.22 * 0.22)),
        ) * (depth_w * spec_w);
        acc += s * w_rgb;
        w_sum += w_rgb;
    }

    let diffused = acc / max(w_sum, vec3<f32>(1e-4));
    let out_rgb = mix(center.rgb, diffused, strength);
    return vec4<f32>(out_rgb, center.a);
}
