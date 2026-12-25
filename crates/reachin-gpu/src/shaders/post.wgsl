struct PostUniforms {
    params: vec4<f32>, // x = dof_strength, y = bloom_strength, z = focus_dist, w = camera_dist
    flags: vec4<u32>,  // x = encode_srgb, y = width, z = height, w = mode
};

@group(0) @binding(0) var scene_hdr: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var<uniform> post: PostUniforms;
@group(0) @binding(4) var bloom_tex: texture_2d<f32>;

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

// Khronos PBR Neutral tone mapper (keeps shadows & mid-grey neutral without ACES contrast/hue shift).
fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let start_compression = 0.76;
    let desaturation = 0.15;
    var color = max(x, vec3<f32>(0.0));
    let m = min(color.r, min(color.g, color.b));
    let offset = select(0.04, m - 6.25 * m * m, m < 0.08);
    color -= vec3<f32>(offset);
    let peak = max(color.r, max(color.g, color.b));
    if (peak < start_compression) {
        return clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    color *= new_peak / peak;
    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return clamp(mix(color, vec3<f32>(new_peak), g), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb_vec(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl * 12.92;
    let hi = 1.055 * pow(max(cl, vec3<f32>(0.0001)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
}

fn finish_post(hdr: vec3<f32>, encode_srgb: bool) -> vec4<f32> {
    var rgb = aces_filmic(hdr);
    if (encode_srgb) {
        rgb = linear_to_srgb_vec(rgb);
    }
    return vec4<f32>(rgb, 1.0);
}

fn linearize_depth(d: f32) -> f32 {
    let near = 0.015;
    let far = 25.0;
    return (near * far) / max(far - d * (far - near), 1e-4);
}

fn vogel_offset(idx: u32, count: u32) -> vec2<f32> {
    let golden = 2.39996323;
    let r = sqrt((f32(idx) + 0.5) / f32(count));
    let theta = f32(idx) * golden;
    return vec2<f32>(cos(theta), sin(theta)) * r;
}

@fragment
fn fs_tonemap_blit(in: FsOut) -> @location(0) vec4<f32> {
    let encode_srgb = post.flags.x != 0u;
    let dims = vec2<i32>(textureDimensions(scene_hdr));
    let px = clamp(vec2<i32>(in.clip_pos.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let hdr = textureLoad(scene_hdr, px, 0).rgb;
    return finish_post(hdr, encode_srgb);
}

fn interleaved_gradient_noise(px: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fs_post(in: FsOut) -> @location(0) vec4<f32> {
    let encode_srgb = post.flags.x != 0u;
    let dof_strength = post.params.x;
    let bloom_strength = post.params.y;
    let focus_dist = post.params.z;
    let camera_dist = post.params.w;

    let dims = vec2<f32>(textureDimensions(scene_hdr));
    let inv_dims = 1.0 / max(dims, vec2<f32>(1.0));
    let px = clamp(vec2<i32>(in.clip_pos.xy), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
    let center_col = textureLoad(scene_hdr, px, 0).rgb;
    if (dof_strength <= 0.001 && bloom_strength <= 0.001) {
        return finish_post(center_col, encode_srgb);
    }

    let center_z = linearize_depth(textureLoad(depth_tex, px, 0));
    var hdr = center_col;

    // 1. Depth-aware macro bokeh DoF (16-tap golden-angle Vogel disk) with focus deadzone.
    let macro_gate = 1.0 - smoothstep(0.22, 1.35, camera_dist);
    let focus_band = max(focus_dist * 0.22, 0.025);
    let dist_from_band = max(abs(center_z - focus_dist) - focus_band, 0.0);
    let coc = clamp(
        dist_from_band / max(focus_dist * 0.55, 0.04) * dof_strength * macro_gate,
        0.0,
        1.0,
    );
    if (coc > 0.015) {
        let radius_px = coc * 12.0;
        var acc = center_col;
        var w_sum = 1.0;
        for (var i = 0u; i < 16u; i = i + 1u) {
            let off = vogel_offset(i, 16u) * radius_px;
            let suv = clamp(in.uv + off * inv_dims, vec2<f32>(0.0), vec2<f32>(1.0));
            let spx = clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
            let s_z = linearize_depth(textureLoad(depth_tex, spx, 0));
            let s_dist = max(abs(s_z - focus_dist) - focus_band, 0.0);
            let s_coc = clamp(
                s_dist / max(focus_dist * 0.55, 0.04) * dof_strength * macro_gate,
                0.0,
                1.0,
            );
            // Prevent sharp in-focus foreground from bleeding into blurred background.
            let depth_guard = select(1.0, smoothstep(0.05, 0.25, s_coc), s_z < center_z - 0.01);
            let w = mix(0.25, 1.0, s_coc) * depth_guard;
            acc += textureSampleLevel(scene_hdr, scene_sampler, suv, 0.0).rgb * w;
            w_sum += w;
        }
        hdr = acc / max(w_sum, 1e-4);
    }

    // 2. 5-level physical Jimenez/tent pyramid bloom (Pro-Mist style highlight glow).
    if (bloom_strength > 0.001) {
        let bloom = textureSampleLevel(bloom_tex, scene_sampler, in.uv, 0.0).rgb;
        hdr += bloom * (bloom_strength * 0.28);
    }

    // 3. Subtle photographic finishing (gated off at bloom_strength == 0 for pure diagnostics).
    let photo_fx = smoothstep(0.0, 0.04, bloom_strength);
    let hdr_luma = dot(hdr, vec3<f32>(0.2126, 0.7152, 0.0722));
    let uv_c = (in.uv - vec2<f32>(0.5)) * vec2<f32>(1.05, 1.0);
    let r2 = dot(uv_c, uv_c);
    // Keep bright HighKey white studio cyclorama clean while adding gentle corner falloff elsewhere.
    let vig_protect = 1.0 - 0.85 * smoothstep(0.55, 0.85, hdr_luma);
    let vig = 1.0 - 0.025 * smoothstep(0.18, 0.72, r2) * photo_fx * vig_protect;
    hdr *= vig;

    var rgb = aces_filmic(hdr);
    let luma_tm = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let midtone_mask = smoothstep(0.02, 0.14, luma_tm) * (1.0 - smoothstep(0.84, 0.98, luma_tm));
    let n1 = interleaved_gradient_noise(in.clip_pos.xy);
    let n2 = interleaved_gradient_noise(in.clip_pos.xy + vec2<f32>(17.0, 31.0));
    let grain = (n1 + n2 - 1.0) * 0.0048 * photo_fx * midtone_mask;
    if (encode_srgb) {
        rgb = clamp(linear_to_srgb_vec(rgb) + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        rgb = clamp(rgb + vec3<f32>(grain * 0.5), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(rgb, 1.0);
}
