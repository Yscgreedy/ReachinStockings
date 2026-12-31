const BUNDLE_ACTIVE: u32 = 2u;

struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    base_color: vec4<f32>,    // rgb = yarn color, w = denier
    skin_color: vec4<f32>,    // rgb = skin color, w = DPF softness
    params_a: vec4<f32>,      // x = sheen, y = oiliness, z = stretch_power, w = s_end
    params_b: vec4<f32>,      // x = welt_height, y = npr_steps, z = highlight_width, w = rim_strength
    params_c: vec4<f32>,      // x = pattern_scale, y = pattern_opacity, z = damage_runs, w = s_start
    top_dye: vec4<f32>,       // linear RGB, w = fiber relief
    motif_dye: vec4<f32>,     // linear RGB, w = yarn variation
    pbr_spec: vec4<f32>,      // x = base_diffuse_roughness, y = specular_roughness, z = specular_roughness_anisotropy, w = specular_ior
    pbr_coat: vec4<f32>,      // x = coat_weight, y = coat_roughness, z = coat_darkening, w = coat_ior
    pbr_fuzz: vec4<f32>,      // rgb = fuzz_color, w = fuzz_weight
    pbr_ext: vec4<f32>,       // x = fuzz_roughness, y = absorption_k, z = fresnel_beta, w = fit ratio
    flags: vec4<u32>,         // x = weave_type, y = style_profile, z = debug_view, w = pass_flags
    extra_flags: vec4<u32>,   // x = pattern_type, y = lighting_preset, z = damage_seed, w = optics flags (bit 1 = active bundle)
    fabric: vec4<f32>, // metres per UV interval, stitch counts per UV interval
    winding: array<vec4<f32>, 9>, // phase-integrated SCY samples
    loads: array<vec4<f32>, 65>,
    pbr_controls: vec4<f32>, // x = primary specular weight, yz = layer tilt deviations, w = automatic base roughness
    groups: array<vec4<f32>,15>, // #146 role-aware effective coefficients
    highlight: vec4<f32>, // rotation (rad), micro gain, roughness variation, explicit anisotropy
    // pass_flags bitmask: 1=is_stocking, 2=has_welt, 4=lace_welt, 8=back_seam, 16=reinf_toe, 32=reinf_heel, 64=reinf_gusset, 128=srgb_encode
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct SkinUniforms {
    joints: array<mat4x4<f32>, 16>,
    feet_xz: vec4<f32>,          // xy = left foot XZ, zw = right foot XZ
    joint_flex: vec4<f32>,       // x = knee_l, y = knee_r, z = hip_l, w = hip_r
    mannequin_flags: vec4<u32>,  // x = mannequin_finish (0 = NaturalSkin, 1 = StudioClay)
    ankle_flex: vec4<f32>,       // x = dorsi_l, y = dorsi_r, z = plantar_l, w = plantar_r
    leg_joints: array<vec4<f32>, 6>, // [l_hip, l_knee, l_ankle, r_hip, r_knee, r_ankle]; w = radius
    knit_bands: array<vec4<f32>, 6>, // low, high, cumulative courses, count
};

@group(0) @binding(1)
var<uniform> skin: SkinUniforms;

@group(0) @binding(2) var knit_cells: texture_2d_array<f32>;
@group(0) @binding(3) var knit_filter: sampler;

struct RenderExt {
    light_view_proj: mat4x4<f32>,
    viewport_size: vec4<f32>,  // xy = w,h; zw = inv_w, inv_h
    fx_params: vec4<f32>,      // x = dof, y = bloom, z = flyaway_fuzz, w = ibl_strength
    shadow_params: vec4<f32>,  // x = shadow_bias, y = shadow_strength, z = use_scene_bg, w = is_backface_pass
};

@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
@group(1) @binding(2) var scene_bg: texture_2d<f32>;
@group(1) @binding(3) var env_map: texture_2d<f32>;
@group(1) @binding(4) var env_sampler: sampler;
@group(1) @binding(5) var<uniform> ext: RenderExt;

// Two banks from reachin_core::knit. Explicit LOD keeps sampling legal
// after cutout branches and filters entire stitches at viewing distance.
fn knit_sample(uv: vec2<f32>, layer: f32, bank: i32, lod: f32) -> vec4<f32> {
    let lo = i32(layer);
    let hi = min(lo + 1, 8);
    let a = textureSampleLevel(knit_cells, knit_filter, uv, lo + bank, lod);
    let b = textureSampleLevel(knit_cells, knit_filter, uv, hi + bank, lod);
    return mix(a, b, fract(layer));
}

fn loaded_cell(uv: vec2<f32>, layer: f32, bank: i32, lod: f32, load: f32) -> vec4<f32> {
    let w = 2.0 * saturate(load);
    let offset = bank + 18 * i32(w);
    let a = knit_sample(uv, layer, offset, lod);
    if (fract(w) == 0.0) { return a; }
    return mix(a, knit_sample(uv, layer, offset + 18, lod), fract(w));
}

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) stretch: f32,
    @location(5) s_param: f32,
    @location(6) joints: vec4<u32>,
    @location(7) weights: vec4<f32>,
    @location(8) metric: vec4<f32>,
    @location(9) gap: f32,
    @location(10) posed_area: f32,
    @location(11) knit: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) stretch: f32,
    @location(5) s_param: f32,
    @location(6) metric: vec4<f32>,
    @location(7) rest_pos: vec3<f32>,
    @location(8) gap: f32,
    @location(9) rest_stretch_proxy: f32,
    @location(10) posed_area: f32,
    @location(11) knit: vec4<f32>,
};

struct BackdropOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) screen_uv: vec2<f32>,
};

struct FloorOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

struct StudioRig {
    l_key: vec3<f32>,
    c_key: vec3<f32>,
    l_fill: vec3<f32>,
    c_fill: vec3<f32>,
    l_rim: vec3<f32>,
    c_rim: vec3<f32>,
    sb_left_dir: vec3<f32>,
    sb_left_col: vec3<f32>,
    sb_right_dir: vec3<f32>,
    sb_right_col: vec3<f32>,
    ambient_sky: vec3<f32>,
    ambient_ground: vec3<f32>,
    bg_low: vec3<f32>,
    bg_mid: vec3<f32>,
    bg_top: vec3<f32>,
    bg_halo: vec3<f32>,
    floor_base: vec3<f32>,
    floor_pool: vec3<f32>,
    floor_grid: vec3<f32>,
    exposure: f32,
    rim_boost: f32,
};

const TAU: f32 = 6.28318530718;

fn safe_pow(x: f32, y: f32) -> f32 {
    return pow(max(x, 0.0001), y);
}

fn safe_pow3(x: vec3<f32>, y: vec3<f32>) -> vec3<f32> {
    return pow(max(x, vec3<f32>(0.0001)), y);
}

fn hash11(p_in: f32) -> f32 {
    var p = fract(p_in * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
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
    let hi = 1.055 * safe_pow3(cl, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
}

fn srgb_to_linear_vec(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl / 12.92;
    let hi = safe_pow3((cl + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, cl <= vec3<f32>(0.04045));
}

fn finish_output(color_hdr: vec3<f32>, alpha: f32, encode_srgb: bool) -> vec4<f32> {
    if ((u.flags.w & 512u) != 0u) {
        return vec4<f32>(max(color_hdr, vec3<f32>(0.0)) * alpha, alpha);
    }
    var rgb = aces_filmic(color_hdr);
    if (encode_srgb) {
        rgb = linear_to_srgb_vec(rgb);
    }
    return vec4<f32>(rgb * alpha, alpha);
}

fn eval_shadow(world_pos: vec3<f32>, n_geo: vec3<f32>) -> f32 {
    let strength = ext.shadow_params.y;
    if (strength <= 0.001) {
        return 1.0;
    }
    let bias = max(ext.shadow_params.x, 0.0015);
    let lp = ext.light_view_proj * vec4<f32>(world_pos + n_geo * bias, 1.0);
    if (lp.w <= 0.0001) {
        return 1.0;
    }
    let ndc = lp.xyz / lp.w;
    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }
    let z_recv = ndc.z - bias * 0.5;
    let ang0 = hash11(dot(world_pos.xz, vec2<f32>(12.9898, 78.233)) + world_pos.y * 37.719) * TAU;
    let ca0 = cos(ang0);
    let sa0 = sin(ang0);

    // Include the receiver texel; the disk alone misses a one-texel blocker at its center.
    let shadow_dims = vec2<i32>(textureDimensions(shadow_map));
    let center_texel = clamp(vec2<i32>(suv * vec2<f32>(shadow_dims)), vec2<i32>(0), shadow_dims - vec2<i32>(1));
    let center_depth = textureLoad(shadow_map, center_texel, 0);
    let search_radius = vec2<f32>(11.0) / vec2<f32>(shadow_dims);
    var blocker_sum = select(0.0, center_depth, center_depth < z_recv);
    var blocker_count = select(0.0, 1.0, center_depth < z_recv);
    for (var i = 1u; i < 12u; i = i + 1u) {
        let r = sqrt((f32(i) + 0.5) / 12.0);
        let theta = f32(i) * 2.39996323;
        let dir = vec2<f32>(cos(theta), sin(theta));
        let rot = vec2<f32>(dir.x * ca0 - dir.y * sa0, dir.x * sa0 + dir.y * ca0);
        let t_uv = clamp(suv + rot * (r * search_radius), vec2<f32>(0.0), vec2<f32>(0.9999));
        let texel = clamp(vec2<i32>(t_uv * vec2<f32>(shadow_dims)), vec2<i32>(0), shadow_dims - vec2<i32>(1));
        let d = textureLoad(shadow_map, texel, 0);
        if (d < z_recv) {
            blocker_sum += d;
            blocker_count += 1.0;
        }
    }
    if (blocker_count < 0.5) {
        return 1.0;
    }

    // PCSS Step 2: Distance-adaptive contact-hardening penumbra radius (ortho depth span = 3.4m).
    let avg_blocker = blocker_sum / blocker_count;
    let dist_m = max(z_recv - avg_blocker, 0.0) * 3.4;
    let lighting = u.extra_flags.y;
    var spread_px = clamp(1.2 + dist_m * 38.0, 1.2, 9.0);
    if (lighting == 2u || lighting == 5u) {
        spread_px = clamp(1.4 + dist_m * 48.0, 1.4, 12.0);
    } else if (lighting == 3u) {
        spread_px = clamp(1.0 + dist_m * 26.0, 1.0, 5.5);
    }

    // Use the same central tap for PCF so distant thin blockers do not vanish.
    let radius = vec2<f32>(spread_px) / vec2<f32>(shadow_dims);
    var sum = textureSampleCompareLevel(shadow_map, shadow_sampler, suv, z_recv);
    for (var i = 1u; i < 16u; i = i + 1u) {
        let r = sqrt((f32(i) + 0.5) / 16.0);
        let theta = f32(i) * 2.39996323;
        let dir = vec2<f32>(cos(theta), sin(theta));
        let rot = vec2<f32>(dir.x * ca0 - dir.y * sa0, dir.x * sa0 + dir.y * ca0);
        let offset = rot * (r * radius);
        sum += textureSampleCompareLevel(shadow_map, shadow_sampler, suv + offset, z_recv);
    }
    return mix(1.0, sum / 16.0, strength);
}

// Bilateral edge-preserving frosted transmission blur for matte yarn & cloth-to-skin air gaps.
fn sample_scene_bg_frosted(px_f: vec2<f32>, bg_dims: vec2<i32>, radius_px: f32) -> vec3<f32> {
    let max_px = bg_dims - vec2<i32>(1);
    let center_px = clamp(vec2<i32>(px_f), vec2<i32>(0), max_px);
    let center = textureLoad(scene_bg, center_px, 0).rgb;
    if (radius_px <= 0.35) {
        return center;
    }
    let center_scale = max(length(center) + 0.12, 0.15);
    let ang0 = hash11(dot(floor(px_f), vec2<f32>(12.9898, 78.233))) * TAU;
    let ca0 = cos(ang0);
    let sa0 = sin(ang0);
    var acc = center;
    var w_sum = 1.0;
    for (var i = 0u; i < 8u; i = i + 1u) {
        let r = sqrt((f32(i) + 0.5) / 8.0);
        let theta = f32(i) * 2.39996323;
        let dir = vec2<f32>(cos(theta), sin(theta));
        let rot = vec2<f32>(dir.x * ca0 - dir.y * sa0, dir.x * sa0 + dir.y * ca0);
        let s_px = clamp(vec2<i32>(px_f + rot * (r * radius_px)), vec2<i32>(0), max_px);
        let tap = textureLoad(scene_bg, s_px, 0).rgb;
        let diff = length(tap - center) / center_scale;
        let spatial_w = exp(-r * r * 1.45);
        let range_w = exp(-diff * diff * 6.5);
        let w = spatial_w * range_w;
        acc += tap * w;
        w_sum += w;
    }
    return acc / max(w_sum, 1e-4);
}

fn sample_ibl_level(dir: vec3<f32>, level: f32) -> vec3<f32> {
    let d = normalize(dir);
    let u_env = atan2(d.z, d.x) / TAU + 0.5;
    let v_env = acos(clamp(d.y, -1.0, 1.0)) / 3.14159265;
    return textureSampleLevel(env_map, env_sampler, vec2<f32>(u_env, v_env), level).rgb;
}

fn sample_ibl_specular(dir: vec3<f32>, roughness: f32) -> vec3<f32> {
    // The final mip is diffuse irradiance, not part of the GGX chain.
    let max_specular_mip = f32(textureNumLevels(env_map) - 2u);
    return sample_ibl_level(dir, clamp(roughness, 0.0, 1.0) * max_specular_mip);
}

fn sample_ibl_diffuse(normal: vec3<f32>) -> vec3<f32> {
    let irradiance_mip = f32(textureNumLevels(env_map) - 1u);
    return sample_ibl_level(normal, irradiance_mip);
}

fn eval_tension_slippage(uv: vec2<f32>, stretch: f32, bias: f32, variation: f32, macro_w: f32) -> vec3<f32> {
    let amp = macro_w * saturate((stretch - 1.10) * 0.85) * (0.20 + 0.80 * variation);
    if (amp <= 0.001) {
        return vec3<f32>(0.0);
    }
    let du = (sin(TAU * (uv.y * 9.0 + uv.x * 3.0)) * 0.65
        + sin(TAU * (uv.y * 23.0 - uv.x * 7.0)) * 0.35) * amp * 0.16;
    let dv = (cos(TAU * (uv.x * 5.0 - uv.y * 11.0)) * 0.60
        + sin(TAU * (uv.x * 13.0 + uv.y * 19.0)) * 0.40) * amp * 0.12;
    let open_mod = sin(TAU * (uv.x * 6.0 + uv.y * 14.0)) * amp * 0.22 * (1.0 + 0.4 * bias);
    return vec3<f32>(du, dv, open_mod);
}

