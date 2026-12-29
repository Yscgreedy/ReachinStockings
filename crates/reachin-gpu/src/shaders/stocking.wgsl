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

// ============================================================================
// 5 Studio Lighting Presets (shared across backdrop, floor, body & stocking)
// ============================================================================

fn get_studio_rig(lighting: u32) -> StudioRig {
    var r: StudioRig;
    if (lighting == 1u) {
        // WarmRim: golden fashion backlight, warm chocolate-slate cyclorama.
        r.l_key = normalize(vec3<f32>(0.48, 0.72, 0.64));
        r.c_key = vec3<f32>(1.18, 0.94, 0.74) * 1.15;
        r.l_fill = normalize(vec3<f32>(-0.72, 0.30, 0.42));
        r.c_fill = vec3<f32>(0.42, 0.44, 0.56) * 0.55;
        r.l_rim = normalize(vec3<f32>(-0.30, 0.55, -0.82));
        r.c_rim = vec3<f32>(1.35, 0.88, 0.52) * 1.35;
        r.sb_left_dir = normalize(vec3<f32>(-0.56, 0.14, 0.82));
        r.sb_left_col = vec3<f32>(1.28, 0.96, 0.68) * 1.05;
        r.sb_right_dir = normalize(vec3<f32>(0.76, 0.16, -0.62));
        r.sb_right_col = vec3<f32>(1.45, 0.88, 0.48) * 1.15;
        r.ambient_sky = vec3<f32>(0.18, 0.15, 0.14);
        r.ambient_ground = vec3<f32>(0.07, 0.055, 0.05);
        r.bg_low = vec3<f32>(0.020, 0.015, 0.016);
        r.bg_mid = vec3<f32>(0.052, 0.038, 0.032);
        r.bg_top = vec3<f32>(0.014, 0.011, 0.013);
        r.bg_halo = vec3<f32>(0.068, 0.044, 0.028);
        r.floor_base = vec3<f32>(0.016, 0.013, 0.013);
        r.floor_pool = vec3<f32>(0.072, 0.054, 0.044);
        r.floor_grid = vec3<f32>(0.11, 0.085, 0.070);
        r.exposure = 0.88;
        r.rim_boost = 1.20;
    } else if (lighting == 2u) {
        // HighKey: bright clean editorial white studio cyclorama (kept just below clipping).
        r.l_key = normalize(vec3<f32>(0.44, 0.78, 0.74));
        r.c_key = vec3<f32>(1.02, 1.00, 0.99) * 1.15;
        r.l_fill = normalize(vec3<f32>(-0.68, 0.38, 0.58));
        r.c_fill = vec3<f32>(0.90, 0.91, 0.94) * 0.68;
        r.l_rim = normalize(vec3<f32>(-0.18, 0.62, -0.78));
        r.c_rim = vec3<f32>(1.00, 1.01, 1.04) * 0.45;
        r.sb_left_dir = normalize(vec3<f32>(-0.48, 0.18, 0.86));
        r.sb_left_col = vec3<f32>(1.06, 1.05, 1.08) * 0.78;
        r.sb_right_dir = normalize(vec3<f32>(0.72, 0.22, -0.66));
        r.sb_right_col = vec3<f32>(1.02, 1.04, 1.08) * 0.66;
        r.ambient_sky = vec3<f32>(0.58, 0.59, 0.62);
        r.ambient_ground = vec3<f32>(0.52, 0.51, 0.52);
        r.bg_low = vec3<f32>(0.70, 0.69, 0.71);
        r.bg_mid = vec3<f32>(0.78, 0.77, 0.79);
        r.bg_top = vec3<f32>(0.74, 0.73, 0.75);
        r.bg_halo = vec3<f32>(0.10, 0.098, 0.10);
        r.floor_base = vec3<f32>(0.68, 0.67, 0.69);
        r.floor_pool = vec3<f32>(0.84, 0.83, 0.85);
        r.floor_grid = vec3<f32>(0.60, 0.60, 0.64);
        r.exposure = 1.00;
        r.rim_boost = 0.42;
    } else if (lighting == 3u) {
        // DramaticDark: moody noir contrast with razor vertical strip highlights.
        r.l_key = normalize(vec3<f32>(0.74, 0.60, 0.48));
        r.c_key = vec3<f32>(1.15, 1.10, 1.18) * 1.25;
        r.l_fill = normalize(vec3<f32>(-0.80, 0.20, 0.30));
        r.c_fill = vec3<f32>(0.26, 0.30, 0.42) * 0.32;
        r.l_rim = normalize(vec3<f32>(-0.32, 0.62, -0.78));
        r.c_rim = vec3<f32>(0.92, 0.96, 1.22) * 1.45;
        r.sb_left_dir = normalize(vec3<f32>(-0.62, 0.12, 0.77));
        r.sb_left_col = vec3<f32>(1.20, 1.18, 1.34) * 1.15;
        r.sb_right_dir = normalize(vec3<f32>(0.78, 0.18, -0.60));
        r.sb_right_col = vec3<f32>(1.10, 1.16, 1.40) * 1.10;
        r.ambient_sky = vec3<f32>(0.09, 0.10, 0.13);
        r.ambient_ground = vec3<f32>(0.035, 0.035, 0.045);
        r.bg_low = vec3<f32>(0.008, 0.009, 0.013);
        r.bg_mid = vec3<f32>(0.020, 0.022, 0.032);
        r.bg_top = vec3<f32>(0.005, 0.006, 0.010);
        r.bg_halo = vec3<f32>(0.032, 0.036, 0.055);
        r.floor_base = vec3<f32>(0.008, 0.009, 0.012);
        r.floor_pool = vec3<f32>(0.038, 0.042, 0.058);
        r.floor_grid = vec3<f32>(0.075, 0.085, 0.115);
        r.exposure = 0.92;
        r.rim_boost = 1.35;
    } else if (lighting == 4u) {
        // AnimeKey: clean cool-pastel studio look tailored for NPR leg ribbons.
        r.l_key = normalize(vec3<f32>(0.45, 0.80, 0.72));
        r.c_key = vec3<f32>(1.04, 1.02, 1.08) * 1.22;
        r.l_fill = normalize(vec3<f32>(-0.70, 0.38, 0.50));
        r.c_fill = vec3<f32>(0.70, 0.72, 0.90) * 0.62;
        r.l_rim = normalize(vec3<f32>(-0.18, 0.65, -0.82));
        r.c_rim = vec3<f32>(0.96, 0.92, 1.20) * 1.15;
        r.sb_left_dir = normalize(vec3<f32>(-0.46, 0.16, 0.87));
        r.sb_left_col = vec3<f32>(1.08, 1.06, 1.22) * 1.05;
        r.sb_right_dir = normalize(vec3<f32>(0.68, 0.22, -0.70));
        r.sb_right_col = vec3<f32>(0.92, 0.90, 1.18) * 0.95;
        r.ambient_sky = vec3<f32>(0.26, 0.27, 0.36);
        r.ambient_ground = vec3<f32>(0.14, 0.13, 0.18);
        r.bg_low = vec3<f32>(0.042, 0.048, 0.072);
        r.bg_mid = vec3<f32>(0.105, 0.115, 0.168);
        r.bg_top = vec3<f32>(0.052, 0.058, 0.092);
        r.bg_halo = vec3<f32>(0.088, 0.085, 0.135);
        r.floor_base = vec3<f32>(0.040, 0.046, 0.068);
        r.floor_pool = vec3<f32>(0.135, 0.145, 0.205);
        r.floor_grid = vec3<f32>(0.18, 0.20, 0.28);
        r.exposure = 0.86;
        r.rim_boost = 1.10;
    } else if (lighting == 5u) {
        // StudioCobalt (Ref 3): rich royal-cobalt cyclorama, bright matte-white circular pedestal,
        // creamy diffused editorial softbox lighting with gentle sculptural cylinder falloff.
        r.l_key = normalize(vec3<f32>(0.42, 0.72, 0.78));
        r.c_key = vec3<f32>(1.02, 1.00, 1.02) * 0.98;
        r.l_fill = normalize(vec3<f32>(-0.70, 0.34, 0.56));
        r.c_fill = vec3<f32>(0.68, 0.72, 0.90) * 0.36;
        r.l_rim = normalize(vec3<f32>(-0.18, 0.60, -0.82));
        r.c_rim = vec3<f32>(0.78, 0.84, 1.06) * 0.38;
        r.sb_left_dir = normalize(vec3<f32>(-0.46, 0.14, 0.88));
        r.sb_left_col = vec3<f32>(1.08, 1.06, 1.16) * 0.56;
        r.sb_right_dir = normalize(vec3<f32>(0.68, 0.18, -0.71));
        r.sb_right_col = vec3<f32>(0.88, 0.92, 1.12) * 0.42;
        r.ambient_sky = vec3<f32>(0.14, 0.16, 0.26);
        r.ambient_ground = vec3<f32>(0.09, 0.10, 0.14);
        r.bg_low = vec3<f32>(0.025, 0.036, 0.092);
        r.bg_mid = vec3<f32>(0.068, 0.098, 0.320);
        r.bg_top = vec3<f32>(0.042, 0.060, 0.200);
        r.bg_halo = vec3<f32>(0.095, 0.112, 0.295);
        r.floor_base = vec3<f32>(0.032, 0.042, 0.068);
        r.floor_pool = vec3<f32>(0.88, 0.89, 0.91);
        r.floor_grid = vec3<f32>(0.64, 0.67, 0.74);
        r.exposure = 0.94;
        r.rim_boost = 0.45;
    } else {
        // FashionSoftbox (default): balanced neutral high-fashion studio.
        r.l_key = normalize(vec3<f32>(0.55, 0.80, 0.72));
        r.c_key = vec3<f32>(1.04, 1.00, 0.98) * 1.05;
        r.l_fill = normalize(vec3<f32>(-0.70, 0.35, 0.45));
        r.c_fill = vec3<f32>(0.68, 0.74, 0.86) * 0.46;
        r.l_rim = normalize(vec3<f32>(-0.15, 0.65, -0.85));
        r.c_rim = vec3<f32>(0.98, 0.99, 1.06) * 0.95;
        r.sb_left_dir = normalize(vec3<f32>(-0.52, 0.16, 0.84));
        r.sb_left_col = vec3<f32>(1.18, 1.16, 1.24) * 1.05;
        r.sb_right_dir = normalize(vec3<f32>(0.72, 0.20, -0.66));
        r.sb_right_col = vec3<f32>(1.04, 1.08, 1.20) * 0.92;
        r.ambient_sky = vec3<f32>(0.18, 0.19, 0.23);
        r.ambient_ground = vec3<f32>(0.08, 0.075, 0.085);
        r.bg_low = vec3<f32>(0.022, 0.024, 0.032);
        r.bg_mid = vec3<f32>(0.062, 0.068, 0.088);
        r.bg_top = vec3<f32>(0.018, 0.021, 0.030);
        r.bg_halo = vec3<f32>(0.056, 0.060, 0.078);
        r.floor_base = vec3<f32>(0.022, 0.024, 0.032);
        r.floor_pool = vec3<f32>(0.088, 0.094, 0.118);
        r.floor_grid = vec3<f32>(0.12, 0.135, 0.17);
        r.exposure = 0.86;
        r.rim_boost = 0.95;
    }
    return r;
}

// ============================================================================
// Vertical Strip Softbox Area-Light Reflection & Shared Skin Shading
// ============================================================================

fn sqr(x: f32) -> f32 {
    return x * x;
}

// ============================================================================
// OpenPBR 1.0 BRDF Building Blocks (Fujii Oren-Nayar, Aniso GGX, Charlie Fuzz)
// ============================================================================

fn eval_oren_nayar_fujii(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.0);
    if (ndotl <= 0.0 || ndotv <= 0.0) {
        return 0.0;
    }
    let r = clamp(roughness, 0.0, 1.0);
    let s = dot(l, v) - ndotl * ndotv;
    let t = select(1.0, max(ndotl, ndotv), s > 0.0);
    let a = 1.0 - 0.5 * (r / (r + 0.33));
    let b = 0.45 * (r / (r + 0.09));
    return ndotl * max(a + b * (s / max(t, 0.001)), 0.0);
}

fn eval_ggx_aniso(
    n: vec3<f32>,
    t: vec3<f32>,
    b: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    roughness: f32,
    aniso: f32,
    f0: f32,
) -> f32 {
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.001);
    if (ndotl <= 0.0) {
        return 0.0;
    }
    let h = normalize(l + v);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);
    let tdoth = dot(t, h);
    let bdoth = dot(b, h);

    let r = clamp(roughness, 0.04, 1.0);
    let alpha = max(r * r, 0.0016);
    let aspect = sqrt(max(1.0 - 0.9 * clamp(aniso, 0.0, 1.0), 0.1));
    // Nylon fibers align along b_dir (vertical), stretching the highlight along the leg cylinder.
    let ax = max(alpha / aspect, 0.004);
    let ay = max(alpha * aspect, 0.004);

    let denom_d = sqr(tdoth / ax) + sqr(bdoth / ay) + sqr(ndoth);
    let d = 1.0 / (3.14159265 * ax * ay * max(denom_d * denom_d, 1e-6));

    let lv = length(vec3<f32>(ax * dot(t, v), ay * dot(b, v), ndotv));
    let ll = length(vec3<f32>(ax * dot(t, l), ay * dot(b, l), ndotl));
    let vis = 0.5 / max(ndotl * lv + ndotv * ll, 1e-4);

    let f = f0 + (1.0 - f0) * safe_pow(1.0 - vdoth, 5.0);
    return min(d * vis * f * ndotl, 6.0);
}

// One dielectric slab per covered ray, no repeated internal reflections.
// Components: unobstructed, transmitted via yarn, reflected, residual loss.
fn filament_budget(cover: f32, tau: f32, cosine: f32, ior: f32) -> vec4<f32> {
    let c = saturate(cover);
    let eta = max(1.0, ior);
    let mu = saturate(cosine);
    let mu_t = sqrt(max(1e-6, 1.0 - (1.0 - mu * mu) / (eta * eta)));
    let rs = (mu - eta * mu_t) / max(1e-6, mu + eta * mu_t);
    let rp = (eta * mu - mu_t) / max(1e-6, eta * mu + mu_t);
    let f = select(0.5 * (rs * rs + rp * rp), 0.0, eta == 1.0);
    let beer = exp(-max(tau, 0.0) / mu_t);
    let through = c * sqr(1.0 - f) * beer;
    let reflected = c * f * (1.0 + sqr(1.0 - f) * beer * beer);
    return vec4<f32>(1.0 - c, through, reflected, max(0.0, c - through - reflected));
}

// Cylinder coordinates s = dot(axis, direction), phi around axis.
// dOmega = ds dphi. Gaussian longitudinal density times a normalized
// cos^8(phi/2) azimuthal lobe. Truncation at the horizon loses energy.
fn filament_lobe(n: vec3<f32>, axis: vec3<f32>, v: vec3<f32>, l: vec3<f32>,
                 rough: f32, spread: f32) -> f32 {
    let nl = dot(n, l);
    if (nl <= 0.0 || dot(n, v) <= 0.0) { return 0.0; }
    let r = reflect(-l, n);
    let sr = dot(axis, r);
    let sv = dot(axis, v);
    let az = (dot(v, r) - sv * sr) / sqrt(max(1e-7, (1.0 - sv * sv) * (1.0 - sr * sr)));
    let azimuth = sqr(sqr(saturate(0.5 + 0.5 * az))) * (64.0 / (35.0 * 3.14159265));
    let sigma = sqrt(sqr(0.025 + 0.45 * rough * rough) + spread * spread);
    return nl * azimuth * 0.39894228 / sigma * exp(-0.5 * sqr((sv - sr) / sigma));
}

// #146. Normal rows are [angle, LR, VR, VT]. Four anchors/layer
// contain [LR, VR, LT, VT] at +incident/-outgoing along/across directions.
// The measured yarn director is unoriented: average both directed lifts.
fn bundle_unoriented(row: vec4<f32>) -> vec3<f32> {
    let r = (row.x+row.y)*0.5;
    return vec3<f32>(r,r,(row.z+row.w)*0.5);
}
fn bundle_lookup(table: array<vec4<f32>,15>, axis: vec3<f32>, n: vec3<f32>,
                 v: vec3<f32>, l: vec3<f32>) -> array<vec4<f32>,3> {
    let delta = (l-v)*0.5;
    let xy = vec2<f32>(dot(axis,delta),dot(cross(n,axis),delta));
    let h = length(xy);
    var result: array<vec4<f32>,3>;
    var t = 0.0;
    if (h > 0.0) { t = saturate(sqr(xy.y/h)); }
    for (var i=0u; i<3u; i++) {
        let offset = 3u + 4u*i;
        let mid = mix(bundle_unoriented(table[offset]),
                      bundle_unoriented(table[offset+2u]),t);
        let far = mix(bundle_unoriented(table[offset+1u]),
                      bundle_unoriented(table[offset+3u]),t);
        let normal = table[i];
        let r = (normal.y+normal.z)*0.5;
        let base = vec3<f32>(r,r,normal.w);
        var coeff = mix(base,mid,min(1.0,2.0*h));
        if (h >= 0.5) {
            coeff = mix(mid,far,saturate((h-0.5)/0.3660254));
        }
        result[i] = vec4<f32>(normal.x,coeff);
    }
    return result;
}

fn bundle_axis(axis: vec3<f32>, n: vec3<f32>, angle: f32) -> vec3<f32> {
    return cos(angle) * axis + sin(angle) * cross(n, axis);
}
fn bundle_tau(tau: f32, a: vec3<f32>, d: vec3<f32>) -> f32 {
    return tau * inverseSqrt(max(0.0625, 1.0 - sqr(dot(a,d))));
}
fn bundle_budget(groups: array<vec4<f32>,3>, axis: vec3<f32>, n: vec3<f32>, v: vec3<f32>,
                 cover: f32, tau: f32, mu: f32, eta: f32) -> vec4<f32> {
    var tr = vec2<f32>(0.0);
    for (var i=0u; i<3u; i++) {
        let m = groups[i];
        let a = bundle_axis(axis,n,m.x);
        tr += m.wz * filament_budget(cover,bundle_tau(tau,a,v),mu,eta).yz;
    }
    return vec4<f32>(1.0-cover,tr,max(0.0,cover-tr.x-tr.y));
}
fn bundle_lobe(groups: array<vec4<f32>,3>, axis: vec3<f32>, n: vec3<f32>, v: vec3<f32>,
               l: vec3<f32>, rough: f32, spread: f32, tau: f32, eta: f32) -> f32 {
    var result = 0.0;
    for (var i=0u; i<3u; i++) {
        let m = groups[i];
        let a = bundle_axis(axis,n,m.x);
        let r = filament_budget(1.0,bundle_tau(tau,a,l),dot(n,l),eta).z;
        result += m.y * r * filament_lobe(n,a,v,l,rough,spread);
    }
    return result;
}

// Analytic convolution of the two #88 stitch harmonics. Coordinates and
// screen derivatives are in stitches. 0.6 pixel Gaussian standard deviation.
fn stitch_signal(cell: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> f32 {
    let q = 2.0 * TAU * 0.6;
    // Reduce the represented stitch center, not its screen derivatives.
    let phase = cell - round(cell);
    let wave = cos(2.0 * TAU * phase) * exp(-0.5 * q * q * (dx*dx + dy*dy));
    return 0.5 * (wave.y - wave.x);
}

// Equal-sample synthetic support quadrature: BOTH complete tables are
// sampled at the two common-frame nodes about their midpoint. Never select
// independently normalized layer rows from different support denominators.
fn displaced_groups(table: array<vec4<f32>,15>, axis: vec3<f32>, n: vec3<f32>,
                    v: vec3<f32>, l: vec3<f32>, offsets: vec2<f32>) -> array<vec4<f32>,3> {
    let a = bundle_lookup(table,bundle_axis(axis,n,offsets.x),n,v,l);
    let b = bundle_lookup(table,bundle_axis(axis,n,offsets.y),n,v,l);
    let angles = vec3<f32>(0.0, offsets);
    var groups: array<vec4<f32>,3>;
    for (var i=0u; i<3u; i++) {
        groups[i] = vec4<f32>(a[i].x + angles[i],0.5*(a[i].yzw+b[i].yzw));
    }
    return groups;
}

fn filtered_budget(table: array<vec4<f32>,15>, axis: vec3<f32>, n: vec3<f32>, v: vec3<f32>,
                   cover: f32, tau: f32, mu: f32, eta: f32, filter_data: vec3<f32>) -> vec4<f32> {
    let l = reflect(-v,n);
    if (all(filter_data.xy == vec2<f32>(0.0))) {
        return bundle_budget(bundle_lookup(table,axis,n,v,l),axis,n,v,cover,tau,mu,eta);
    }
    let neg = displaced_groups(table,axis,n,v,l,-filter_data.xy);
    let pos = displaced_groups(table,axis,n,v,l, filter_data.xy);
    return mix(bundle_budget(neg,axis,n,v,cover,tau,mu,eta),
               bundle_budget(pos,axis,n,v,cover,tau,mu,eta),0.5+0.5*filter_data.z);
}

fn filtered_lobe(table: array<vec4<f32>,15>, axis: vec3<f32>, n: vec3<f32>, v: vec3<f32>,
                 l: vec3<f32>, rough: f32, spread: f32, tau: f32, eta: f32, filter_data: vec3<f32>) -> f32 {
    if (all(filter_data.xy == vec2<f32>(0.0))) {
        return bundle_lobe(bundle_lookup(table,axis,n,v,l),axis,n,v,l,rough,spread,tau,eta);
    }
    let neg = displaced_groups(table,axis,n,v,l,-filter_data.xy);
    let pos = displaced_groups(table,axis,n,v,l, filter_data.xy);
    return mix(bundle_lobe(neg,axis,n,v,l,rough,spread,tau,eta),
               bundle_lobe(pos,axis,n,v,l,rough,spread,tau,eta),0.5+0.5*filter_data.z);
}

// Periodic stitch coordinates keep the orientation perturbation on the yarn.
// Fade it before the shortest period falls below four pixels.
fn filament_tilt(cell: vec2<f32>, footprint: f32) -> f32 {
    let fade = 1.0 - smoothstep(0.035, 0.12, footprint);
    return fade * 0.18 * sin(TAU * (cell.x + cell.y)) * sin(TAU * (cell.x - cell.y));
}

// The legacy strip mixes main and coat roughness in a single artistic lobe.
fn weighted_strip_gain(total_gain: f32, coat_gain: f32, specular_weight: f32) -> f32 {
    if (specular_weight == 1.0) {
        return total_gain;
    }
    return mix(coat_gain, total_gain, specular_weight);
}

fn eval_charlie_fuzz(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.0);
    if (ndotl <= 0.0 || ndotv <= 0.0) {
        return 0.0;
    }
    let h = normalize(l + v);
    let ndoth = clamp(dot(n, h), 0.0, 1.0);
    let r = clamp(roughness, 0.05, 1.0);
    let inv_alpha = 1.0 / max(r * r, 0.0025);
    let sin2h = max(1.0 - ndoth * ndoth, 0.0);
    let d = (2.0 + inv_alpha) * safe_pow(sin2h, inv_alpha * 0.5) / TAU;
    let v_ash = 1.0 / max(4.0 * (ndotl + ndotv - ndotl * ndotv), 0.02);
    return min(d * v_ash * ndotl, 2.5);
}

fn eval_strip_softbox(
    r_dir: vec3<f32>,
    n: vec3<f32>,
    v_dir: vec3<f32>,
    strip_dir: vec3<f32>,
    half_width: f32,
    roughness: f32,
) -> f32 {
    // Compare horizontal azimuth of reflection vector vs vertical strip softbox.
    let r_xz = normalize(vec2<f32>(r_dir.x, r_dir.z) + vec2<f32>(1e-5, 0.0));
    let s_xz = normalize(vec2<f32>(strip_dir.x, strip_dir.z) + vec2<f32>(1e-5, 0.0));
    let horiz_align = dot(r_xz, s_xz);

    // Smooth feathered Gaussian vertical strip profile (sleek silk ribbon, never a harsh stripe).
    let sigma = max(half_width + roughness * 0.22, 0.025);
    let ang_d = acos(clamp(horiz_align, -1.0, 1.0));
    let edge = exp(-(ang_d * ang_d) / (2.0 * sigma * sigma));

    // Smooth vertical taper along the leg cylinder.
    let vert_fade = 1.0 - smoothstep(0.66, 0.99, abs(r_dir.y - strip_dir.y * 0.45));

    // Gentle Fresnel roll-off for silk grazing glow.
    let ndotv = clamp(dot(n, v_dir), 0.0, 1.0);
    let fresnel_boost = 0.35 + 0.65 * safe_pow(1.0 - ndotv, 2.2);

    // Conserve energy as roughness widens the strip.
    let energy_norm = mix(1.0, 0.30, clamp(roughness, 0.0, 1.0));
    return edge * vert_fade * fresnel_boost * energy_norm;
}

fn textile_roughness(base: f32, tension: f32, grain: f32, winding_roughness: f32,
                     weave_alpha: f32, pat: f32, fiber_variance: f32) -> f32 {
    let rough = base * (1.06 - 0.30 * tension) + 0.06 * grain + winding_roughness
        + 0.03 * (1.0 - weave_alpha) + 0.05 * pat;
    return clamp(sqrt(sqr(rough) + fiber_variance), 0.12, 0.92);
}

struct StripShape {
    widths: vec2<f32>,
    roughness: f32,
};

fn eval_strip_pair(r_dir: vec3<f32>, n: vec3<f32>, v_dir: vec3<f32>, rig: StudioRig,
                   shape: StripShape) -> vec3<f32> {
    let left = eval_strip_softbox(r_dir, n, v_dir, rig.sb_left_dir, shape.widths.x, shape.roughness);
    let right = eval_strip_softbox(r_dir, n, v_dir, rig.sb_right_dir, shape.widths.y, shape.roughness);
    return rig.sb_left_col * left + rig.sb_right_col * right;
}

fn eval_weighted_strip_pair(
    r_dir: vec3<f32>, n: vec3<f32>, v_dir: vec3<f32>, rig: StudioRig,
    primary_shape: StripShape, retained_shape: StripShape,
    total_gain: f32, coat_gain: f32, specular_weight: f32, shared_shape: bool,
) -> vec3<f32> {
    // Preserve the legacy operation order at the default shape and avoid
    // sampling a second lobe when there is no retained coat contribution.
    if (shared_shape || coat_gain == 0.0) {
        return eval_strip_pair(r_dir, n, v_dir, rig, primary_shape)
            * weighted_strip_gain(total_gain, coat_gain, specular_weight);
    }
    let retained = eval_strip_pair(r_dir, n, v_dir, rig, retained_shape) * coat_gain;
    if (specular_weight == 0.0) {
        return retained;
    }
    return retained + eval_strip_pair(r_dir, n, v_dir, rig, primary_shape)
        * ((total_gain - coat_gain) * specular_weight);
}

fn closest_point_on_segment(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> vec4<f32> {
    let ab = b - a;
    let denom = max(dot(ab, ab), 1e-6);
    let t = clamp(dot(p - a, ab) / denom, 0.0, 1.0);
    return vec4<f32>(a + ab * t, t);
}

// Pose-aware inter-leg capsule AO using the opposite leg's posed thigh and calf segments.
fn eval_inter_leg_ao(world_pos: vec3<f32>, rest_pos: vec3<f32>, n_geo: vec3<f32>) -> f32 {
    let is_left = rest_pos.x >= 0.0;
    let base_idx = select(0, 3, is_left);
    let hip = skin.leg_joints[base_idx];
    let knee = skin.leg_joints[base_idx + 1];
    let ankle = skin.leg_joints[base_idx + 2];

    let c1 = closest_point_on_segment(world_pos, hip.xyz, knee.xyz);
    let r1 = mix(hip.w, knee.w, c1.w);
    let v1 = c1.xyz - world_pos;
    let d1 = length(v1);
    let gap1 = d1 - r1;
    let dir1 = v1 / max(d1, 1e-4);
    let occ1 = (1.0 - smoothstep(0.0, 0.125, gap1)) * saturate(dot(n_geo, dir1) * 0.65 + 0.35);

    let c2 = closest_point_on_segment(world_pos, knee.xyz, ankle.xyz);
    let r2 = mix(knee.w, ankle.w, c2.w);
    let v2 = c2.xyz - world_pos;
    let d2 = length(v2);
    let gap2 = d2 - r2;
    let dir2 = v2 / max(d2, 1e-4);
    let occ2 = (1.0 - smoothstep(0.0, 0.115, gap2)) * saturate(dot(n_geo, dir2) * 0.65 + 0.35);

    let occ = max(occ1, occ2);
    return clamp(1.0 - 0.32 * occ, 0.66, 1.0);
}

fn eval_skin_micro(rest_pos: vec3<f32>) -> vec4<f32> {
    let fw = max(length(fwidth(rest_pos)), 1e-5);
    // Pore-scale skin relief (~1.6-3.5mm) faded out cleanly before aliasing at full-leg distance.
    let pore_fade = 1.0 - smoothstep(0.00055, 0.0022, fw);
    let p_hi = rest_pos * 410.0;
    let p_mid = rest_pos * 185.0;
    let gx = sin(p_hi.x + cos(p_hi.y * 1.3)) * cos(p_hi.z - p_hi.y * 0.7)
        + 0.45 * sin(p_mid.y * 1.7 + p_mid.x);
    let gy = cos(p_hi.y - sin(p_hi.z * 1.1)) * sin(p_hi.x + p_hi.z * 0.8)
        + 0.45 * cos(p_mid.z * 1.5 - p_mid.x);
    let micro_rough = (0.5 * sin(p_mid.x + p_mid.y * 1.2) * cos(p_mid.z * 1.1)) * pore_fade;

    // Macro subdermal melanin/hemoglobin variation (1.5-5cm wavelengths, alias-free).
    let m1 = sin(rest_pos.y * 23.0 + rest_pos.x * 29.0) * cos(rest_pos.z * 21.0 - rest_pos.y * 13.0);
    let m2 = sin(rest_pos.y * 57.0 - rest_pos.z * 43.0) * cos(rest_pos.x * 51.0 + rest_pos.y * 37.0);
    let subdermal_mottle = clamp(m1 * 0.018 + m2 * 0.010, -0.028, 0.028);
    return vec4<f32>(gx * pore_fade, gy * pore_fade, micro_rough, subdermal_mottle);
}

fn eval_studio_skin(
    n_geo: vec3<f32>,
    v_dir: vec3<f32>,
    world_pos: vec3<f32>,
    rest_pos: vec3<f32>,
    s_param: f32,
    skin_lin: vec3<f32>,
    style: u32,
    rig: StudioRig,
    welt_shadow: f32,
) -> vec3<f32> {
    let ndotv = max(dot(n_geo, v_dir), 0.02);
    let inter_ao = eval_inter_leg_ao(world_pos, rest_pos, n_geo);
    let shadow = eval_shadow(world_pos, n_geo);
    let ndotl = dot(n_geo, rig.l_key);
    let diff_k = max(ndotl, 0.0) * shadow;
    let diff_f = max(dot(n_geo, rig.l_fill), 0.0);

    // Local anterior/posterior estimate in bind space for anatomical subdermal color distribution.
    let leg_cx = select(-0.095, 0.095, rest_pos.x >= 0.0);
    let rad_xz = vec2<f32>(rest_pos.x - leg_cx, rest_pos.z);
    let rad_dir_z = rad_xz.y / max(length(rad_xz), 0.01);
    let front_w = smoothstep(-0.25, 0.55, rad_dir_z);
    let back_w = smoothstep(-0.25, 0.55, -rad_dir_z);

    let micro = eval_skin_micro(rest_pos);
    let knee_blush = exp(-sqr((s_param - 0.50) / 0.075)) * mix(0.45, 1.0, front_w);
    let ankle_blush = exp(-sqr((s_param - 0.13) / 0.062));
    let foot_blush = (1.0 - smoothstep(0.0, 0.085, s_param)) * 0.35;
    let blush = saturate(knee_blush * 0.72 + ankle_blush * 0.45 + foot_blush);

    let shin_bone = smoothstep(0.20, 0.28, s_param) * (1.0 - smoothstep(0.40, 0.48, s_param)) * front_w;
    let venous = (exp(-sqr((s_param - 0.50) / 0.065)) * back_w
        + exp(-sqr((s_param - 0.18) / 0.08)) * (1.0 - front_w)) * 0.65;
    let subdermal_tint = mix(vec3<f32>(1.0), vec3<f32>(1.07, 0.93, 0.91), blush * 0.65)
        * mix(vec3<f32>(1.0), vec3<f32>(0.99, 1.005, 1.022), shin_bone * 0.65)
        + skin_lin * vec3<f32>(-0.024, 0.004, 0.020) * venous;
    let skin_toned = max(subdermal_tint * skin_lin * (1.0 + micro.w), vec3<f32>(0.0));

    // Curvature-driven pre-integrated RGB wrap-diffuse + warm shadow-terminator scatter.
    let curv = clamp(length(fwidth(n_geo)) / max(length(fwidth(world_pos)), 1e-4) * 0.045, 0.25, 1.35);
    let sss_wrap = clamp((vec3<f32>(ndotl) + vec3<f32>(0.42, 0.24, 0.14)) / vec3<f32>(1.42, 1.24, 1.14), vec3<f32>(0.0), vec3<f32>(1.0));
    let sss_rgb = max(sss_wrap - vec3<f32>(max(ndotl, 0.0)), vec3<f32>(0.0)) * mix(0.45, 1.0, shadow);
    let term_scatter = exp(-sqr((ndotl - 0.03) / 0.24)) * vec3<f32>(1.0, 0.30, 0.12) * (0.18 * curv) * mix(0.45, 1.0, shadow);

    let hemi = n_geo.y * 0.5 + 0.5;
    let ibl_diff = sample_ibl_diffuse(n_geo);
    let ambient = mix(mix(rig.ambient_ground, rig.ambient_sky, hemi), ibl_diff * 0.58, ext.fx_params.w * 0.45);

    let rim = safe_pow(1.0 - ndotv, 2.8) * max(dot(n_geo, rig.l_rim) * 0.5 + 0.5, 0.0) * rig.rim_boost;
    let h_k = normalize(rig.l_key + v_dir);

    // Local tangent basis for micro-normal & dual-lobe GGX skin specular (IOR 1.40 -> F0 0.028).
    let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n_geo.y) > 0.92);
    let t_s = normalize(cross(up_ref, n_geo));
    let b_s = cross(n_geo, t_s);
    let n_skin = normalize(n_geo + (t_s * micro.x + b_s * micro.y) * 0.055);
    let r_epidermal = clamp(0.46 + micro.z * 0.12, 0.30, 0.68);
    let r_sebum = clamp(0.24 + micro.z * 0.06, 0.16, 0.38);
    let sebum_w = 0.22 + 0.08 * shin_bone;
    let spec_epi = eval_ggx_aniso(n_skin, t_s, b_s, v_dir, rig.l_key, r_epidermal, 0.0, 0.028);
    let spec_seb = eval_ggx_aniso(n_skin, t_s, b_s, v_dir, rig.l_key, r_sebum, 0.0, 0.028);
    let skin_spec = (spec_epi * 0.78 + spec_seb * sebum_w) * shadow;
    let peach_fuzz = eval_charlie_fuzz(n_skin, v_dir, rig.l_key, 0.78) * 0.09 * skin_toned;

    // Gentle vertical strip reflection on bare skin for cohesive studio presence.
    let r_dir = reflect(-v_dir, n_skin);
    let sb_l = eval_strip_softbox(r_dir, n_skin, v_dir, rig.sb_left_dir, 0.20, r_epidermal);
    let sb_r = eval_strip_softbox(r_dir, n_skin, v_dir, rig.sb_right_dir, 0.18, r_epidermal + 0.05);
    let skin_sb = (rig.sb_left_col * sb_l + rig.sb_right_col * sb_r) * 0.042;

    // Soft studio ambient occlusion near the floor contact.
    let floor_ao = smoothstep(0.0, 0.14, world_pos.y) * 0.22 + 0.78;

    // Gallery-grade warm matte porcelain / sculpt clay finish for mannequin clarity.
    if (skin.mannequin_flags.x == 1u) {
        let clay_albedo = vec3<f32>(0.68, 0.65, 0.62);
        let on_k = eval_oren_nayar_fujii(n_geo, v_dir, rig.l_key, 0.52);
        let on_f = eval_oren_nayar_fujii(n_geo, v_dir, rig.l_fill, 0.58);
        let clay_spec = safe_pow(max(dot(n_geo, h_k), 0.0), 18.0) * 0.065;
        let clay_rim = safe_pow(1.0 - ndotv, 2.4) * (0.45 + 0.55 * max(dot(n_geo, rig.l_rim), 0.0)) * rig.rim_boost;
        let clay_reflection = reflect(-v_dir, n_geo);
        let clay_sb_l = eval_strip_softbox(clay_reflection, n_geo, v_dir, rig.sb_left_dir, 0.20, 0.55);
        let clay_sb_r = eval_strip_softbox(clay_reflection, n_geo, v_dir, rig.sb_right_dir, 0.18, 0.60);
        let clay_sb = (rig.sb_left_col * clay_sb_l + rig.sb_right_col * clay_sb_r) * 0.032;
        var clay_col = clay_albedo * (ambient * 0.92 + rig.c_key * on_k * 0.78 + rig.c_fill * on_f * 0.40)
            + rig.c_key * clay_spec
            + rig.c_rim * clay_rim * 0.24
            + clay_sb;
        clay_col *= floor_ao * welt_shadow;
        if (style == 2u) {
            let cel = smoothstep(0.24, 0.31, diff_k);
            let lit = clay_albedo * (rig.c_key * 0.58 + vec3<f32>(0.42)) * 1.02;
            let shd = clay_albedo * vec3<f32>(0.76, 0.74, 0.80) * (0.68 + rig.ambient_sky * 0.35);
            clay_col = mix(shd, lit, cel) + rig.c_rim * clay_rim * 0.16;
            clay_col *= floor_ao * welt_shadow;
        }
        return clay_col * rig.exposure;
    }

    var col = skin_toned * (ambient + rig.c_key * diff_k * 0.72 + rig.c_fill * diff_f * 0.34)
        + skin_toned * rig.c_key * (sss_rgb * 0.34 + term_scatter * 0.48)
        + rig.c_key * (skin_spec + peach_fuzz)
        + rig.c_rim * rim * 0.18
        + skin_sb;

    col *= floor_ao * welt_shadow * inter_ao;

    if (style == 2u) {
        let cel = smoothstep(0.24, 0.31, diff_k);
        let lit = skin_toned * (rig.c_key * 0.62 + vec3<f32>(0.42)) * 1.03;
        let shd = skin_toned * vec3<f32>(0.80, 0.68, 0.76) * (0.68 + rig.ambient_sky * 0.35);
        col = mix(shd, lit, cel) + rig.c_rim * rim * 0.14;
        col *= floor_ao * welt_shadow * inter_ao;
    }

    return col * rig.exposure;
}

// ============================================================================
// Studio Cyclorama Backdrop (fullscreen triangle)
// ============================================================================

@vertex
fn vs_backdrop(@builtin(vertex_index) vid: u32) -> BackdropOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: BackdropOut;
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.screen_uv = p * 0.5 + 0.5;
    return out;
}

@fragment
fn fs_backdrop(in: BackdropOut) -> @location(0) vec4<f32> {
    let encode_srgb = (u.flags.w & 128u) != 0u;
    let rig = get_studio_rig(u.extra_flags.y);
    let uv = in.screen_uv;

    let horizon = smoothstep(0.04, 0.44, uv.y) * (1.0 - smoothstep(0.46, 0.98, uv.y));
    let top_fade = smoothstep(0.42, 1.0, uv.y);
    let center_d = length((uv - vec2<f32>(0.5, 0.44)) * vec2<f32>(1.05, 1.32));
    let halo = exp(-center_d * center_d * 2.5);
    let vignette = 1.0 - smoothstep(0.55, 1.25, length((uv - vec2<f32>(0.5, 0.48)) * vec2<f32>(1.15, 1.0)));

    var bg = mix(rig.bg_low, rig.bg_mid, horizon);
    bg = mix(bg, rig.bg_top, top_fade * 0.85);
    bg += rig.bg_halo * halo;
    bg *= (0.74 + 0.26 * vignette);

    return finish_output(bg * rig.exposure, 1.0, encode_srgb);
}

// ============================================================================
// Studio Radial Floor Plane & Foot Contact Shadow (y = -0.0015)
// ============================================================================

@vertex
fn vs_floor(@builtin(vertex_index) vid: u32) -> FloorOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-4.5, -4.5),
        vec2<f32>(4.5, -4.5),
        vec2<f32>(4.5, 4.5),
        vec2<f32>(-4.5, -4.5),
        vec2<f32>(4.5, 4.5),
        vec2<f32>(-4.5, 4.5),
    );
    let c = corners[vid];
    let world = vec3<f32>(c.x, -0.0015, c.y);
    var out: FloorOut;
    out.clip_pos = u.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    return out;
}

@fragment
fn fs_floor(in: FloorOut) -> @location(0) vec4<f32> {
    let encode_srgb = (u.flags.w & 128u) != 0u;
    let rig = get_studio_rig(u.extra_flags.y);
    let p = in.world_pos.xz;
    let fw = fwidth(p);

    let r = length(p);
    let above_floor = smoothstep(0.0, 0.08, u.camera_pos.y);
    let radial_alpha = (1.0 - smoothstep(0.55, 3.6, r)) * above_floor;
    if (radial_alpha < 0.002) {
        discard;
    }

    let is_cobalt = u.extra_flags.y == 5u;
    let pool = exp(-dot(p - vec2<f32>(0.0, 0.06), p - vec2<f32>(0.0, 0.06)) * 1.45);
    var col = mix(rig.floor_base, rig.floor_pool, pool);

    if (is_cobalt) {
        // Clean matte-white circular studio pedestal disc matching Ref 3 turntable.
        let disc_aa = max(length(fw) * 1.2, 0.004);
        let disc = 1.0 - smoothstep(0.415 - disc_aa, 0.425 + disc_aa, r);
        let slate_floor = vec3<f32>(0.028, 0.036, 0.058);
        let pedestal_white = vec3<f32>(0.86, 0.87, 0.89) * (0.94 + 0.06 * (1.0 - smoothstep(0.0, 0.42, r)));
        col = mix(slate_floor, pedestal_white, disc);
    } else {
        // Subtle anti-aliased studio reference rings & grid lines.
        let grid_scale = 2.0;
        let g_uv = abs(fract(p * grid_scale - 0.5) - 0.5) / max(fw * grid_scale, vec2<f32>(0.0005));
        let g_line = 1.0 - min(min(g_uv.x, g_uv.y), 1.0);
        let ring_d = abs(fract(r * 2.0 - 0.5) - 0.5) / max(length(fw) * 2.0, 0.0005);
        let ring_line = 1.0 - min(ring_d, 1.0);
        let grid_fade = (1.0 - smoothstep(0.6, 2.6, r)) * 0.14;
        col += rig.floor_grid * max(g_line * 0.7, ring_line * 0.55) * grid_fade;
    }

    // Dynamic dual-foot soft contact shadow anchored to posed foot XZ positions.
    let fl = skin.feet_xz.xy;
    let fr = skin.feet_xz.zw;
    let foot_l = (p - fl) / vec2<f32>(0.056, 0.138);
    let foot_r = (p - fr) / vec2<f32>(0.056, 0.138);
    let contact_l = exp(-dot(foot_l, foot_l) * 1.85);
    let contact_r = exp(-dot(foot_r, foot_r) * 1.85);

    let sole_l = (p - fl) / vec2<f32>(0.040, 0.106);
    let sole_r = (p - fr) / vec2<f32>(0.040, 0.106);
    let ao_core = max(exp(-dot(sole_l, sole_l) * 2.5), exp(-dot(sole_r, sole_r) * 2.5));

    let mid_feet = 0.5 * (fl + fr);
    let cast_p = (p - (mid_feet + vec2<f32>(-0.11, -0.17))) / vec2<f32>(0.26, 0.24);
    let cast_shd = exp(-dot(cast_p, cast_p) * 1.45);

    let floor_shadow = eval_shadow(in.world_pos, vec3<f32>(0.0, 1.0, 0.0));
    let shadow_factor = clamp(
        (1.0 - (ao_core * 0.60 + max(contact_l, contact_r) * 0.30 + cast_shd * 0.14))
            * mix(0.68, 1.0, floor_shadow),
        0.18,
        1.0,
    );
    col *= shadow_factor;

    return finish_output(col * rig.exposure, radial_alpha * 0.94, encode_srgb);
}

// ============================================================================
// Mannequin & Stocking Surface Shader
// ============================================================================

@vertex
fn vs_shadow(in: VertexIn) -> @builtin(position) vec4<f32> {
    let pre_posed = (u.flags.w & 256u) != 0u;
    var posed_pos = in.position;
    if (!pre_posed) {
        let j = min(in.joints, vec4<u32>(15u));
        let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
        let w = select(vec4<f32>(1.0, 0.0, 0.0, 0.0), in.weights / w_sum, w_sum > 0.0001);
        let m_skin = w.x * skin.joints[j.x]
            + w.y * skin.joints[j.y]
            + w.z * skin.joints[j.z]
            + w.w * skin.joints[j.w];
        posed_pos = (m_skin * vec4<f32>(in.position, 1.0)).xyz;
    }
    return ext.light_view_proj * vec4<f32>(posed_pos, 1.0);
}

fn eval_vertex(in: VertexIn) -> VertexOut {
    let pre_posed = (u.flags.w & 256u) != 0u;
    var posed_pos = in.position;
    var posed_n = normalize(in.normal);
    var posed_t = normalize(in.tangent.xyz);
    if (!pre_posed) {
        let j = min(in.joints, vec4<u32>(15u));
        let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
        let w = select(vec4<f32>(1.0, 0.0, 0.0, 0.0), in.weights / w_sum, w_sum > 0.0001);

        let m_skin = w.x * skin.joints[j.x]
            + w.y * skin.joints[j.y]
            + w.z * skin.joints[j.z]
            + w.w * skin.joints[j.w];

        posed_pos = (m_skin * vec4<f32>(in.position, 1.0)).xyz;
        let posed_n_raw = (m_skin * vec4<f32>(in.normal, 0.0)).xyz;
        let posed_t_raw = (m_skin * vec4<f32>(in.tangent.xyz, 0.0)).xyz;

        posed_n = select(normalize(in.normal), normalize(posed_n_raw), dot(posed_n_raw, posed_n_raw) > 1e-8);
        posed_t = select(normalize(in.tangent.xyz), normalize(posed_t_raw), dot(posed_t_raw, posed_t_raw) > 1e-8);
    }

    let is_left = in.position.x >= 0.0;
    let knee_flex = select(skin.joint_flex.y, skin.joint_flex.x, is_left);
    let hip_flex = select(skin.joint_flex.w, skin.joint_flex.z, is_left);
    let s = in.s_param;
    let theta_cos = cos(in.uv.x * TAU);
    let front = max(theta_cos, 0.0);
    let back = max(-theta_cos, 0.0);

    let dk_front = (s - 0.50) / 0.075;
    let dk_back = (s - 0.50) / 0.065;
    let dh_back = (s - 0.85) / 0.09;

    let knee_stretch = 0.62 * knee_flex * front * exp(-dk_front * dk_front);
    let knee_compress = -0.30 * knee_flex * back * exp(-dk_back * dk_back);
    let glute_stretch = 0.42 * hip_flex * back * exp(-dh_back * dh_back);
    let dyn_stretch = clamp((in.stretch + knee_stretch + knee_compress + glute_stretch) * u.pbr_ext.w, 0.75, 2.8);

    var out: VertexOut;
    out.clip_pos = u.view_proj * vec4<f32>(posed_pos, 1.0);
    out.world_pos = posed_pos;
    out.rest_pos = in.position;
    out.metric = in.metric;
    out.gap = in.gap;
    out.posed_area = in.posed_area;
    out.normal = posed_n;
    out.tangent = vec4<f32>(posed_t, in.tangent.w);
    out.uv = in.uv;
    out.stretch = dyn_stretch;
    out.rest_stretch_proxy = clamp(in.stretch * u.pbr_ext.w, 0.75, 2.8);
    out.s_param = in.s_param;
    return out;
}

@vertex
fn vs_flyaway(in: VertexIn, @builtin(instance_index) inst: u32) -> VertexOut {
    var out = eval_vertex(in);
    let offset = 0.00025 + f32(inst) * 0.00028;
    out.world_pos += out.normal * offset;
    out.clip_pos = u.view_proj * vec4<f32>(out.world_pos, 1.0);
    // Pack normalized shell depth [0, 1] into gap for smooth layer attenuation.
    out.gap = f32(inst) / 3.0;
    return out;
}

fn flyaway_wisp(uv: vec2<f32>, freq: vec2<f32>, layer: f32) -> f32 {
    let u_wrap = fract(uv.x);
    let phase = vec2<f32>(u_wrap, uv.y) * freq + vec2<f32>(layer * 7.3, layer * 13.1);
    let warp = sin(u_wrap * 18.0 * TAU + layer * 3.0);
    let wisp = 0.5 + 0.5 * sin(fract(phase.x) * TAU + sin(phase.y * 0.5) * 1.4);
    let wisp2 = 0.5 + 0.5 * cos(fract(phase.y * 0.7) * TAU - warp * 1.2);
    return smoothstep(0.32, 0.90, wisp * wisp2);
}

@fragment
fn fs_flyaway(in: VertexOut) -> @location(0) vec4<f32> {
    let uv_fw = abs(fwidth(in.uv));
    if (in.s_param < u.params_c.w || in.s_param > u.params_a.w) {
        discard;
    }
    let encode_srgb = (u.flags.w & 128u) != 0u;
    let rig = get_studio_rig(u.extra_flags.y);
    let n = normalize(in.normal);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let ndotv = abs(dot(n, v_dir));
    let rim = safe_pow(1.0 - ndotv, 2.8);
    let layer = clamp(in.gap, 0.0, 1.0);

    // Integer circumferential frequency keeps the duplicated UV seam continuous.
    let scale = 1.0 + 0.35 * layer;
    let freq = vec2<f32>(round(140.0 * scale), 220.0 * scale);
    let footprint = max(uv_fw.x * freq.x, uv_fw.y * freq.y);
    let resolved = 1.0 - smoothstep(0.16, 0.50, footprint);
    // Mean of smoothstep(0.32, 0.90, wisp * wisp2) for two uniform phases.
    let strand = mix(0.153, flyaway_wisp(in.uv, freq, layer), resolved);

    // Powdery matte velvet yarns get a soft backlit halo; glossy oiled nylon stays sleek.
    let fuzz_scale = mix(0.28, 1.0, clamp(u.pbr_fuzz.w * 2.2, 0.0, 1.0)) * (1.0 - 0.55 * u.params_a.y);
    let alpha = saturate(rim * strand * ext.fx_params.z * fuzz_scale * mix(0.22, 0.04, layer));
    let yarn_luma = dot(u.base_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let eff_fuzz_rgb = mix(u.base_color.rgb * 1.45 + vec3<f32>(0.025), u.pbr_fuzz.rgb, smoothstep(0.06, 0.35, yarn_luma));
    let backlight = rig.c_rim * 0.85 + rig.c_key * (0.30 + 0.25 * rim) + rig.ambient_sky * 0.45;
    let fuzz_col = eff_fuzz_rgb * backlight * rig.exposure;
    return finish_output(fuzz_col, alpha, encode_srgb);
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    return eval_vertex(in);
}

fn heat_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    if (x < 0.33) {
        return mix(vec3<f32>(0.08, 0.25, 0.85), vec3<f32>(0.10, 0.82, 0.72), x / 0.33);
    } else if (x < 0.66) {
        return mix(vec3<f32>(0.10, 0.82, 0.72), vec3<f32>(0.98, 0.82, 0.14), (x - 0.33) / 0.33);
    } else {
        return mix(vec3<f32>(0.98, 0.82, 0.14), vec3<f32>(0.95, 0.18, 0.16), (x - 0.66) / 0.34);
    }
}

fn aa_stripe(dist_to_edge: f32, half_width: f32, fw: f32) -> f32 {
    let w = max(fw * 0.85, 0.004);
    return 1.0 - smoothstep(half_width - w, half_width + w, dist_to_edge);
}

// Scalloped lace welt with picot trim, diagonal tulle, floral medallions & silicone sheen.
// Returns vec3(alpha, relief_bump, silicone_sheen).
fn eval_lace(u_coord: f32, s: f32, s_end: f32, welt_h: f32, uv_fw: vec2<f32>) -> vec3<f32> {
    let d = s_end - s;
    if (d < 0.0 || d > welt_h) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let t = d / max(welt_h, 0.001);
    let fw_u = uv_fw.x;
    let fw_t = uv_fw.y / max(welt_h, 0.001);

    let scallop_phase = u_coord * 14.0 * TAU;
    let scallops = abs(sin(scallop_phase));
    let scallop_edge = 0.84 - 0.13 * scallops;
    let edge_aa = max(fw_t * 1.1, 0.015);
    let edge_cut = 1.0 - smoothstep(scallop_edge - edge_aa, scallop_edge + edge_aa, t);

    let picot = smoothstep(0.65, 0.92, abs(sin(u_coord * 56.0 * TAU)))
        * (1.0 - smoothstep(0.015, 0.055, abs(t - scallop_edge)));

    let tulle_f = 34.0;
    let t1 = abs(fract(u_coord * tulle_f + t * 5.2) - 0.5);
    let t2 = abs(fract(u_coord * tulle_f - t * 5.2) - 0.5);
    let tulle_aa = clamp(max(fw_u * tulle_f, fw_t * 5.2), 0.02, 0.22);
    let tulle = (1.0 - smoothstep(0.045, 0.045 + tulle_aa, min(t1, t2))) * 0.62;

    let cell_u = fract(u_coord * 14.0) - 0.5;
    let cell_t = (t - 0.50) * 1.15;
    let r_med = length(vec2<f32>(cell_u, cell_t));
    let ang = atan2(cell_t, cell_u);
    let petals = 0.5 + 0.5 * cos(ang * 6.0);
    let outer_ring = 1.0 - smoothstep(0.05, 0.11, abs(r_med - (0.20 + 0.045 * petals)));
    let center_bud = 1.0 - smoothstep(0.045, 0.095, r_med);
    let secondary = 1.0 - smoothstep(0.04, 0.085, length(vec2<f32>(abs(cell_u) - 0.36, (t - 0.64) * 1.3)));
    let floral = clamp(outer_ring * 0.85 + center_bud + secondary * 0.72, 0.0, 1.0);

    let solid_band = 1.0 - smoothstep(0.18, 0.28, t);
    let rib_trim = (1.0 - smoothstep(0.015, 0.045, abs(t - 0.23))) * 0.85;
    let silicone_sheen = (1.0 - smoothstep(0.02, 0.065, abs(t - 0.085)))
        * (0.75 + 0.25 * sin(u_coord * 2.0 * TAU))
        + (1.0 - smoothstep(0.015, 0.05, abs(t - 0.155))) * 0.65;

    let alpha = clamp(
        solid_band + edge_cut * max(max(tulle, floral * 0.96), max(rib_trim, picot * 0.9)),
        0.0,
        1.0,
    );
    let relief = clamp(floral * 0.85 + rib_trim * 0.75 + picot * 0.6 + tulle * 0.25, 0.0, 1.0) * alpha;
    return vec3<f32>(alpha, relief, clamp(silicone_sheen, 0.0, 1.0));
}

// ============================================================================
// Procedural Patterns (TopStripes, PolkaDot, Argyle, HeartMotif)
// Returns motif coverage before opacity.
// ============================================================================

// Match baker.rs in garment space, widening boundaries at a distance.
fn eval_pattern(kind: u32, uv: vec2<f32>, fw: vec2<f32>, sc: f32) -> f32 {
    if (kind == 0u) { return 0.0; }
    if (kind == 1u) {
        let d = (u.params_a.w - uv.y) * max(sc, 0.5) - 0.045;
        let nearest = clamp(round(d / 0.032), 0.0, 2.0);
        let aa = max(0.0010625, fw.y * max(sc, 0.5) * 0.5);
        return 1.0 - smoothstep(0.0074375 - aa, 0.0074375 + aa, abs(d - nearest * 0.032));
    }
    if (kind == 2u) {
        let freq = max(floor(vec2<f32>(10.0, 14.0) * sc + 0.5), vec2<f32>(3.0, 4.0));
        let g = uv * freq;
        let cell = fract(vec2<f32>(g.x + (floor(g.y) % 2.0) * 0.5, g.y)) - 0.5;
        let aa = max(length(fw * freq) * 0.5, 0.025);
        return 1.0 - smoothstep(0.185 - aa, 0.185 + aa, length(cell));
    }
    if (kind == 3u) {
        let freq = max(floor(vec2<f32>(6.0, 9.0) * sc + 0.5), vec2<f32>(2.0, 3.0));
        let cell = abs(fract(uv * freq) - 0.5);
        let d = cell.x + cell.y - 0.48;
        let aa = max(0.02, 0.5 * length(fw * freq));
        let diamond = 1.0 - smoothstep(-aa, aa, d);
        let stitch = 1.0 - smoothstep(0.03 - aa, 0.03 + aa, abs(d));
        return min(1.0, diamond * 0.60 + stitch * 0.90);
    }
    let freq = max(floor(vec2<f32>(8.0, 12.0) * sc + 0.5), vec2<f32>(3.0, 4.0));
    let p = (fract(uv * freq) - 0.5) * 2.8 + vec2<f32>(0.0, 0.15);
    let q = dot(p, p) - 1.0;
    let aa = max(0.08, length(fw * freq) * 1.5);
    return 1.0 - smoothstep(-aa, aa, q*q*q - p.x*p.x*p.y*p.y*p.y);
}

fn eval_diamond_jacquard(uv: vec2<f32>, fw: vec2<f32>, sc: f32) -> vec3<f32> {
    let macro_cols = max(floor(7.0 * sc + 0.5), 2.0);
    let macro_rows = max(floor(15.0 * sc + 0.5), 4.0);
    let d1 = abs(fract(uv.x * macro_cols + uv.y * macro_rows) - 0.5);
    let d2 = abs(fract(uv.x * macro_cols - uv.y * macro_rows) - 0.5);
    let m_aa = max(length(fw * vec2<f32>(macro_cols, macro_rows)) * 0.65, 0.03);
    let diamond_zone = smoothstep(0.16 - m_aa, 0.28 + m_aa, min(d1, d2));

    let micro_cols = macro_cols * 6.0;
    let micro_rows = macro_rows * 6.0;
    let ry = uv.y * micro_rows;
    let stagger = (floor(ry) % 2.0) * 0.5;
    let fx = fract(uv.x * micro_cols + stagger) - 0.5;
    let fy = fract(ry) - 0.5;
    let f_aa = max(length(fw * vec2<f32>(micro_cols, micro_rows)) * 0.65, 0.04);
    let dot_fade = 1.0 - smoothstep(0.30, 0.85, max(fw.x * micro_cols, fw.y * micro_rows));
    let raw_dot = 1.0 - smoothstep(0.24 - f_aa, 0.38 + f_aa, length(vec2<f32>(fx, fy)));
    let dot = mix(0.45, raw_dot, dot_fade);

    let mask = clamp(diamond_zone * (0.28 + 0.72 * dot), 0.0, 1.0);
    // Multiply slopes by raw_dot (which reaches 0 before cell boundaries) for C1 continuity.
    let nx = -fx * 3.2 * raw_dot * diamond_zone * dot_fade;
    let ny = -fy * 3.2 * raw_dot * diamond_zone * dot_fade;
    return vec3<f32>(mask, nx, ny);
}

fn eval_eyelet_lace(
    uv: vec2<f32>,
    fw: vec2<f32>,
    sc: f32,
    stretch: f32,
    variation: f32,
    macro_w: f32,
) -> vec3<f32> {
    let cols = max(floor(22.0 * sc + 0.5), 6.0);
    let rows = max(floor(48.0 * sc + 0.5), 12.0);
    let warp_amp = macro_w * saturate((stretch - 1.15) * 0.65) * (0.25 + 0.75 * variation) * 0.024;
    let warp_x = sin(TAU * (uv.y * 9.0 + uv.x * 5.0)) * warp_amp;
    let warp_y = cos(TAU * (uv.x * 7.0 - uv.y * 11.0)) * warp_amp;
    let gx = (uv.x + warp_x) * cols;
    let gy = (uv.y + warp_y) * rows;
    let stagger = (floor(gy) % 2.0) * 0.5;
    let fx = fract(gx + stagger) - 0.5;
    let fy = fract(gy) - 0.5;
    let aa = clamp(max(fw.x * cols, fw.y * rows) * 0.65, 0.025, 0.22);

    let wave_u = sin(uv.y * rows * TAU + sin(uv.x * cols * 0.5 * TAU) * 0.85) * 0.07;
    let rib_f = fract(gx + wave_u) - 0.5;
    let main_rib = 1.0 - smoothstep(0.055, 0.145 + aa * 0.45, abs(rib_f));

    let c1 = abs(fract(gx + gy) - 0.5);
    let c2 = abs(fract(gx - gy) - 0.5);
    let diag_mesh = (1.0 - smoothstep(0.045, 0.115 + aa * 0.45, min(c1, c2))) * 0.85;

    let r = length(vec2<f32>(fx, fy));
    let ang = atan2(fy, fx);
    let petal = 0.25 + 0.05 * cos(ang * 6.0);
    let ring = 1.0 - smoothstep(0.035, 0.088 + aa * 0.35, abs(r - petal));
    let bud = 1.0 - smoothstep(0.040, 0.085 + aa * 0.35, r);
    let eyelet_void = 1.0 - smoothstep(0.10, 0.18 + aa * 0.35, r);

    let threads = clamp(main_rib * 0.92 + diag_mesh + ring * 0.88 + bud * 0.62, 0.0, 1.0);
    let coverage = clamp(threads * (1.0 - 0.84 * eyelet_void * (1.0 - bud)), 0.0, 1.0);
    let nx = -rib_f * 1.6 * main_rib - fx * 1.4 * ring;
    let ny = -fy * 1.5 * (ring + bud) + (c1 - c2) * diag_mesh * 0.45;
    return vec3<f32>(coverage, nx, ny);
}

fn eval_filament_glint(
    cell: vec2<f32>,
    n: vec3<f32>,
    fiber_t: vec3<f32>,
    fiber_b: vec3<f32>,
    v_dir: vec3<f32>,
    l_dir: vec3<f32>,
    footprint: f32,
    macro_w: f32,
    sheen: f32,
    oiliness: f32,
    dpf_softness: f32,
) -> f32 {
    let fade = macro_w * (1.0 - smoothstep(0.09, 0.32, footprint));
    if (fade <= 0.001) {
        return 0.0;
    }
    let id = floor(cell * 1.5);
    let h1 = hash11(id.x * 127.1 + id.y * 311.7);
    let h2 = hash11(id.x * 269.5 + id.y * 183.3);
    let h3 = hash11(id.x * 419.2 + id.y * 371.9);
    let spark = smoothstep(0.55, 0.88, h3);
    let facet_n = normalize(n + fiber_t * (h1 - 0.5) * 1.15 + fiber_b * (h2 - 0.5) * 0.85);
    let h = normalize(l_dir + v_dir);
    let ndoth = max(dot(facet_n, h), 0.0);
    let sigma = sqrt(0.065 * 0.065 + 0.55 * footprint * footprint);
    let ang = acos(clamp(ndoth, 0.0, 1.0));
    let lobe = exp(-0.5 * sqr(ang / sigma)) * sqr(0.065 / sigma);
    let crispness = 1.15 - 0.55 * saturate(dpf_softness / 100.0);
    return fade * spark * lobe * (0.35 + 0.65 * sheen + 0.45 * oiliness) * crispness;
}

fn yarn_grain(uv: vec2<f32>, fw: vec2<f32>) -> f32 {
    let drift = sin(TAU * (3.0 * uv.x + 2.0 * uv.y));
    let grain = 0.5 * sin(TAU * (17.0 * uv.x + uv.y) + drift)
        + 0.3 * sin(TAU * (41.0 * uv.x - 5.0 * uv.y) + 1.7 * drift)
        + 0.2 * sin(TAU * (2.0 * uv.x + 67.0 * uv.y) + drift);
    return grain * (1.0 - smoothstep(0.22, 0.68, max(fw.x * 41.0, fw.y * 67.0)));
}

// ============================================================================
// Procedural Runs / Ladders (damage_runs, damage_seed)
// Returns vec3(open_ladder_factor, rung_factor, gathered_edge_factor).
// ============================================================================

fn eval_runs(uv: vec2<f32>, s: f32, damage_runs: f32, seed: u32) -> vec3<f32> {
    if (damage_runs <= 0.01) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let count = i32(clamp(floor(damage_runs * 6.0) + 1.0, 1.0, 6.0));
    var ladder_open = 0.0;
    var rungs = 0.0;
    var edge_gather = 0.0;

    for (var i = 0; i < 6; i = i + 1) {
        if (i >= count) {
            break;
        }
        let fi = f32(i);
        let fs = f32(seed) * 0.173;
        let u_center = hash11(fi * 17.31 + fs * 31.7 + 1.13);
        let s_bot = 0.16 + hash11(fi * 23.17 + fs * 13.3 + 4.7) * 0.30;
        let s_len = 0.16 + hash11(fi * 41.91 + fs * 19.7 + 9.2) * 0.32;
        let s_top = min(s_bot + s_len, 0.92);

        // Slight organic horizontal wander along the vertical wale.
        let wobble = sin(s * 38.0 + fi * 4.3 + fs) * 0.0028;
        let du = abs(fract(uv.x - (u_center + wobble) + 0.5) - 0.5);

        let v_in = smoothstep(s_bot - 0.02, s_bot + 0.03, s) * (1.0 - smoothstep(s_top - 0.03, s_top + 0.02, s));
        let half_w = (0.006 + 0.014 * damage_runs) * (0.65 + 0.45 * sin((s - s_bot) / max(s_top - s_bot, 0.05) * 3.14159));

        let core = (1.0 - smoothstep(half_w * 0.65, half_w * 1.15, du)) * v_in;
        let edge = (1.0 - smoothstep(0.0, half_w * 0.72, abs(du - half_w * 1.12))) * v_in;

        // Delicate horizontal snapped rungs bridging the ladder.
        let rung_wave = abs(sin(s * 240.0 + fi * 2.1));
        let rung = smoothstep(0.76, 0.96, rung_wave) * core;

        ladder_open = max(ladder_open, core);
        rungs = max(rungs, rung);
        edge_gather = max(edge_gather, edge);
    }

    return vec3<f32>(ladder_open, rungs, edge_gather);
}

// F = d(position) / d(relaxed chart). Screen-space derivatives cancel
// the common projection on a triangle, including after joint skinning.
fn fabric_strain(x: vec3<f32>, y: vec3<f32>, a: vec2<f32>, b: vec2<f32>) -> vec4<f32> {
    let det = a.x * b.y - a.y * b.x;
    if (abs(det) <= 1e-6 * length(a) * length(b)) { return vec4<f32>(0.0); }
    let du = (x * b.y - y * a.y) / det;
    let dv = (y * a.x - x * b.x) / det;
    let lengths = vec2<f32>(length(du), length(dv));
    let area = length(cross(du, dv));
    let product = lengths.x * lengths.y;
    if (min(lengths.x, lengths.y) < 1e-5 || area <= 1e-5 * product) { return vec4<f32>(0.0); }
    return vec4<f32>(lengths, clamp(dot(du, dv) / product, -1.0, 1.0), area);
}

// Pose-driven local compression micro-wrinkles at ankle dorsiflexion, Achilles, and popliteal fossa.
// Returns vec4(ny_bump, nx_bump, fold_gather, fold_ao); strictly neutral (0,0,0,1) in pure A-Pose.
fn eval_pose_wrinkles(
    uv: vec2<f32>,
    s: f32,
    knee_flex: f32,
    ankle_dorsi: f32,
    ankle_plantar: f32,
    uv_fw: vec2<f32>,
) -> vec4<f32> {
    if (knee_flex <= 0.001 && ankle_dorsi <= 0.001 && ankle_plantar <= 0.001) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let theta_cos = cos(uv.x * TAU);
    let front = smoothstep(-0.15, 0.72, theta_cos);
    let back = smoothstep(-0.15, 0.72, -theta_cos);
    let chevron = sin(uv.x * 2.0 * TAU) * 0.012;

    let fade_y = 1.0 - smoothstep(0.18, 0.55, uv_fw.y * 58.0);
    var ny = 0.0;
    var nx = 0.0;
    var gather = 0.0;
    var valley = 0.0;

    // Anterior ankle dorsiflexion micro-wrinkles (e.g. above loafers in Ref 2).
    let d_env = ankle_dorsi * front * exp(-sqr((s - 0.165) / 0.032));
    if (d_env > 0.002) {
        let ph = (s + chevron) * 58.0 * TAU;
        let v = 0.5 - 0.5 * sin(ph);
        ny += cos(ph) * d_env * 0.36 * fade_y;
        nx += sin(uv.x * 2.0 * TAU) * sin(ph) * d_env * 0.10 * fade_y;
        gather += v * d_env * 0.24 * fade_y;
        valley += v * d_env * fade_y;
    }

    // Posterior Achilles plantarflexion creases.
    let p_env = ankle_plantar * back * exp(-sqr((s - 0.155) / 0.028));
    if (p_env > 0.002) {
        let ph = (s - chevron * 0.6) * 52.0 * TAU;
        let v = 0.5 - 0.5 * sin(ph);
        ny += cos(ph) * p_env * 0.28 * fade_y;
        gather += v * p_env * 0.20 * fade_y;
        valley += v * p_env * fade_y;
    }

    // Popliteal fossa (back of knee) compression folds.
    let k_env = knee_flex * back * exp(-sqr((s - 0.50) / 0.045));
    if (k_env > 0.002) {
        let ph = (s + chevron * 0.8) * 44.0 * TAU;
        let v = 0.5 - 0.5 * sin(ph);
        ny += cos(ph) * k_env * 0.38 * fade_y;
        nx += sin(uv.x * 2.0 * TAU) * sin(ph) * k_env * 0.12 * fade_y;
        gather += v * k_env * 0.26 * fade_y;
        valley += v * k_env * fade_y;
    }

    let fold_ao = clamp(1.0 - valley * 0.28, 0.74, 1.0);
    return vec4<f32>(ny, nx, gather, fold_ao);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let pf = u.flags.w;
    let is_stocking = (pf & 1u) != 0u;
    let has_welt = (pf & 2u) != 0u;
    let lace_welt = (pf & 4u) != 0u;
    let back_seam = (pf & 8u) != 0u;
    let reinf_toe = (pf & 16u) != 0u;
    let reinf_heel = (pf & 32u) != 0u;
    let reinf_gusset = (pf & 64u) != 0u;
    let encode_srgb = (pf & 128u) != 0u;

    let style = u.flags.y;
    let debug_view = u.flags.z;
    let pattern_type = u.extra_flags.x;
    let lighting_preset = u.extra_flags.y;
    let damage_seed = u.extra_flags.z;

    let pre_posed = (pf & 256u) != 0u;
    let uv_fw = fwidth(in.uv);
    let s_fw = abs(fwidth(in.s_param));
    let cell_dx = dpdx(in.uv) * u.fabric.zw;
    let cell_dy = dpdy(in.uv) * u.fabric.zw;
    let a = dpdx(in.uv) * u.fabric.xy;
    let b = dpdy(in.uv) * u.fabric.xy;
    let raw = fabric_strain(dpdx(in.world_pos), dpdy(in.world_pos), a, b);
    let rest = fabric_strain(dpdx(in.rest_pos), dpdy(in.rest_pos), a, b);
    let measured = select(
        raw.w > 0.0 && rest.w > 0.0 && in.metric.w > 0.0,
        raw.w > 0.0 && in.metric.w > 0.0,
        pre_posed,
    );
    var strain = raw;
    var smooth_area = in.stretch;
    if (measured && pre_posed) {
        // The upload already measured the solved chart, not the bind mesh.
        smooth_area = clamp(in.metric.w / (u.fabric.x * u.fabric.y), 0.75, 2.8);
    } else if (measured) {
        // Smooth only the rest chart. Apply the relative pose change once.
        let avg_rest = in.metric / vec4<f32>(u.fabric.xy, 1.0, u.fabric.x * u.fabric.y);
        strain = vec4<f32>(avg_rest.xy * raw.xy / rest.xy,
            clamp(avg_rest.z + raw.z - rest.z, -1.0, 1.0), avg_rest.w * raw.w / rest.w);
        if (in.posed_area > 0.0) {
            // Transport the legacy rest look by the chart-area weighted posed
            // vertex area, not the discontinuous per-triangle derivative.
            let rest_bias = max(in.rest_stretch_proxy - 1.35, 0.0) * 0.35;
            let relative_area = in.posed_area / in.metric.w;
            smooth_area = clamp((avg_rest.w + rest_bias) * relative_area, 0.72, 2.8);
        } else {
            let flex_delta = max(in.stretch - 1.35, 0.0) * 0.35;
            smooth_area = clamp(avg_rest.w + flex_delta, 0.72, 2.8);
        }
    }
    let is_left_leg = in.rest_pos.x >= 0.0;
    let knee_flex_leg = select(skin.joint_flex.y, skin.joint_flex.x, is_left_leg);
    let ankle_dorsi_leg = select(skin.ankle_flex.y, skin.ankle_flex.x, is_left_leg);
    let ankle_plantar_leg = select(skin.ankle_flex.w, skin.ankle_flex.z, is_left_leg);
    if (knee_flex_leg > 0.001) {
        let theta_c = cos(in.uv.x * TAU);
        let patella = smoothstep(0.55, 0.96, theta_c) * exp(-sqr((in.s_param - 0.505) / 0.048));
        let side_hollow = smoothstep(0.10, 0.55, abs(sin(in.uv.x * TAU))) * smoothstep(-0.2, 0.5, theta_c) * exp(-sqr((in.s_param - 0.50) / 0.055));
        smooth_area = clamp(smooth_area * (1.0 + 0.24 * knee_flex_leg * patella - 0.08 * knee_flex_leg * side_hollow), 0.72, 2.8);
    }
    let stretch = clamp(select(in.stretch, strain.w, measured), 0.75, 2.8);
    let is_backface = ext.shadow_params.w > 0.5;
    let n_geo = normalize(in.normal) * select(1.0, -1.0, is_backface);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let ndotv_geo = max(dot(n_geo, v_dir), 0.03);

    let rig = get_studio_rig(lighting_preset);
    let skin_lin = srgb_to_linear_vec(u.skin_color.rgb);
    let s_end = u.params_a.w;
    let welt_h = u.params_b.x;

    // Subtle welt contact shadow right beneath the elastic/lace hem on bare skin.
    var body_welt_shadow = 1.0;
    if (!is_stocking && has_welt) {
        let d_above = in.s_param - s_end;
        if (d_above > -0.004 && d_above < 0.028) {
            body_welt_shadow = mix(0.70, 1.0, smoothstep(-0.002, 0.022, d_above));
        }
    }

    if (!is_stocking) {
        let skin_col = eval_studio_skin(n_geo, v_dir, in.world_pos, in.rest_pos, in.s_param, skin_lin, style, rig, body_welt_shadow);
        var shaded_skin = finish_output(skin_col, 1.0, encode_srgb);
        if ((pf & 1024u) != 0u) {
            // Private opaque-HDR skin ID; the SSS pass restores alpha before compositing.
            shaded_skin.a = 2.0;
        }
        return shaded_skin;
    }

    if (in.s_param < u.params_c.w || in.s_param > s_end) {
        discard;
    }

    // --- Stocking Debug Modes ---
    if (debug_view == 8u || debug_view == 9u) {
        if (in.gap < 0.0) { return finish_output(vec3<f32>(0.18), 1.0, encode_srgb); }
        let mask = vec3<f32>(select(0.0, 1.0, in.gap <= 0.00005));
        return finish_output(select(heat_ramp(saturate(in.gap / 0.004)), mask, debug_view == 9u), 1.0, encode_srgb);
    }
    if (debug_view >= 4u && debug_view <= 7u) {
        if (!measured) { return finish_output(vec3<f32>(0.18), 1.0, encode_srgb); }
        let value = raw[debug_view - 4u];
        let t = select(0.5 + 0.5 * log2(max(value, 1e-5)), 0.5 + 0.5 * value, debug_view == 6u);
        return finish_output(heat_ramp(t), 1.0, encode_srgb);
    } else if (debug_view == 2u) {
        let g_uv = in.uv * vec2<f32>(16.0, 24.0);
        let g_fw = uv_fw * vec2<f32>(16.0, 24.0);
        let gx = abs(fract(g_uv.x) - 0.5);
        let gy = abs(fract(g_uv.y) - 0.5);
        let line = max(aa_stripe(gx, 0.035, g_fw.x), aa_stripe(gy, 0.035, g_fw.y));
        let checker = (floor(g_uv.x) + floor(g_uv.y)) % 2.0;
        var c = mix(vec3<f32>(0.17, 0.21, 0.27), vec3<f32>(0.33, 0.37, 0.45), checker);
        c = mix(c, vec3<f32>(0.96, 0.74, 0.26), line * 0.88);
        return finish_output(c, 1.0, encode_srgb);
    } else if (debug_view == 3u) {
        let diff_k = max(dot(n_geo, rig.l_key), 0.0);
        let diff_f = max(dot(n_geo, rig.l_fill), 0.0);
        let rim = safe_pow(1.0 - ndotv_geo, 2.5) * 0.16;
        let clay = vec3<f32>(0.24, 0.26, 0.30) * (0.35 + 0.65 * diff_k + 0.22 * diff_f)
            + vec3<f32>(0.65, 0.72, 0.82) * rim;
        let major_scale = vec2<f32>(20.0, 32.0);
        let g_uv = in.uv * major_scale;
        let g_fw = uv_fw * major_scale;
        let major_line = max(
            aa_stripe(abs(fract(g_uv.x) - 0.5), 0.032, g_fw.x),
            aa_stripe(abs(fract(g_uv.y) - 0.5), 0.032, g_fw.y),
        );
        let sub_uv = g_uv * 2.0;
        let sub_fw = g_fw * 2.0;
        let minor_line = max(
            aa_stripe(abs(fract(sub_uv.x) - 0.5), 0.025, sub_fw.x),
            aa_stripe(abs(fract(sub_uv.y) - 0.5), 0.025, sub_fw.y),
        ) * 0.28;
        let wire_col = mix(clay, vec3<f32>(0.42, 0.88, 0.98), clamp(major_line * 0.92 + minor_line, 0.0, 1.0));
        return finish_output(wire_col, 1.0, encode_srgb);
    }

    // --- Unified Industrial Micro-Weave with fwidth Anti-Aliasing ---
    let weave_type = u.flags.x;
    let sheen = u.params_a.x;
    let oiliness = u.params_a.y;
    let stretch_power = u.params_a.z;
    let npr_steps = u.params_b.y;
    let hi_width = u.params_b.z;
    let rim_strength = u.params_b.w;
    let pattern_scale = u.params_c.x;
    let pattern_opacity = u.params_c.y;
    let damage_runs = u.params_c.z;

    // Physical viewing distance prevents high-DPI displays from resolving
    // individual loops in a full garment view. Pixel footprint further limits
    // detail at grazing angles and on smaller render targets.
    let eye_distance = distance(u.camera_pos.xyz, in.world_pos);
    let macro_weight = 1.0 - smoothstep(0.15, 0.38, eye_distance);
    let plain = weave_type == 0u;
    let grain = yarn_grain(in.uv, uv_fw) * u.motif_dye.w * select(1.0, mix(0.18, 1.0, macro_weight), plain);
    let dye = mix(u.base_color.rgb, u.top_dye.rgb, smoothstep(u.params_c.w, s_end, in.s_param));
    var denier = u.base_color.w * (1.0 + 0.09 * grain);
    var yarn = saturate(dye * (1.0 - 0.12 * grain));
    var n_pert = vec2<f32>(0.0, 0.0);
    var weave_alpha = 1.0;
    var knot_highlight = 0.0;
    var silicone_band = 0.0;
    var cutout_alpha = 1.0;
    var in_solid_region = false;
    var in_lace_region = false;
    var in_eyelet_lace = false;
    var glint_cell = in.uv * u.fabric.zw;
    var glint_footprint = 1.0;

    var tension = smoothstep(0.8, 2.4, stretch);
    var bias = 0.0;
    var loop_load = 0.0;
    // Mirror reachin_core::tension::Table for the current material axes.
    if (measured && u.loads[0].w > 0.0) {
        let e = clamp(strain.xy - 1.0, vec2<f32>(0.0), vec2<f32>(2.0));
        let f = e * 32.0;
        let i = min(vec2<u32>(f), vec2<u32>(63u));
        let w = f - vec2<f32>(i);
        let signed_e = clamp(strain.xy - 1.0, vec2<f32>(-1.0), vec2<f32>(2.0));
        let g = u.loads[1].z;
        let nu = u.loads[1].w;
        let elastic = (2.0*g/(1.0-nu))*(signed_e + nu*signed_e.yx);
        let load = max(vec2<f32>(0.0), elastic + vec2<f32>(
            mix(u.loads[i.x].x, u.loads[i.x + 1u].x, w.x),
            mix(u.loads[i.y].y, u.loads[i.y + 1u].y, w.y)
        ) + u.loads[0].z * e.x * e.y * e.yx);
        let total = load.x + load.y + g * abs(strain.z);
        let d = total + u.loads[0].w;
        tension = total / d;
        bias = (load.x - load.y) / d;
        loop_load = tension;
    }
    var strand_mass = 1.0;
    var strand_axis = vec2<f32>(0.0, 1.0);
    var coherence = select(1.0, 0.6, weave_type <= 1u);
    var silk = 0.0;
    let use_filaments = measured && style == 0u;
    var tilt = 0.0;
    var winding_roughness = 0.0;
    if (weave_type <= 1u) {
        let ribbed = weave_type == 1u;
        let freq = u.fabric.zw;
        let wale = max(floor(freq.x / 5.0 + 0.5), 1.0);
        let pitch = uv_fw * freq;
        let footprint = max(pitch.x, pitch.y);
        glint_footprint = footprint;
        if (use_filaments) { tilt = filament_tilt(in.uv * freq, footprint); }
        let resolved = 1.0 - smoothstep(0.12, 0.46, footprint);
        let detail = select(macro_weight, 1.0, ribbed) * resolved;
        // Keep the broad sheen and grazing silhouette tied to physical
        // distance. Changing viewport resolution must not add a second lobe.
        silk = select(1.0 - select(detail, macro_weight, use_filaments), 0.0, ribbed);
        var opening = stretch;
        if (measured) { opening = sqrt(strain.w) * strain.x / strain.y * (1.0 + 0.25 * bias); }
        let layer = clamp((opening - 0.75) * 4.0, 0.0, 8.0);
        // The last mip integrates a whole stitch. Its mean optical mass is
        // one by construction, so changing gauge cannot change distant dye.
        let mean_cover = loaded_cell(vec2<f32>(0.5), layer, 0, 7.0, loop_load).a;
        // A grazing ray crosses the sides of loops as well as their tops.
        // Keep the same total mass when redistributing it over that area.
        let grazing = 1.0 - clamp(ndotv_geo, 0.0, 1.0);
        var cover_scale = 1.0;
        var twist = vec4<f32>(0.0);
        if (measured && u.winding[0].x > 0.0) {
            let f = clamp((sqrt(strain.w) - 0.75) * 4.0, 0.0, 8.0);
            let i = u32(f);
            twist = mix(u.winding[i], u.winding[min(i + 1u, 8u)], fract(f));
            let cover_stretch = mix(mix(stretch, smooth_area, silk), min(in.stretch, 1.08), 1.0 - smoothstep(0.030, 0.072, in.s_param));
            cover_scale = (1.0 - exp(-twist.x / cover_stretch)) / mean_cover;
            winding_roughness = 0.12 * twist.w;
        }
        let base_cover = saturate(mean_cover * cover_scale);
        let oblique_cover = 1.0 - safe_pow(max(1.0 - base_cover, 1e-4), 1.0 / safe_pow(max(ndotv_geo, 0.09), 1.05));
        let loop_side_cover = mix(base_cover, 1.0, safe_pow(1.0 - clamp(ndotv_geo, 0.0, 1.0), 1.25) * 0.88);
        let projected_cover = mix(base_cover, max(oblique_cover, loop_side_cover), silk);
        weave_alpha = projected_cover;
        strand_mass = 1.0 / max(0.01, base_cover);
        if (detail > 0.0) {
            let lod = log2(max(1.0, 128.0 * footprint));
            let slip = eval_tension_slippage(in.uv, stretch, bias, u.motif_dye.w, macro_weight);
            let cell = in.uv * freq + vec2<f32>(0.32, -0.21) * grain + slip.xy;
            glint_cell = cell;
            let slip_layer = clamp(layer + slip.z * 4.0, 0.0, 8.0);
            let surface = loaded_cell(cell, slip_layer, 0, lod, loop_load);
            let optical = loaded_cell(cell, slip_layer, 9, lod, loop_load);
            weave_alpha = mix(projected_cover, saturate(surface.a * cover_scale), detail);
            strand_mass = mix(1.0, 4.0 * optical.z, detail) / max(0.01, weave_alpha);
            n_pert = (surface.xy * 255.0 - 128.0) / 127.0 * (0.58 * detail / sqrt(stretch));

            // Blend unoriented fiber axes before decoding the half angle.
            let axis2 = (optical.xy * 255.0 - 128.0) / 127.0;
            let axis = mix(vec2<f32>(-0.6, 0.0), axis2 / max(0.01, surface.a), detail);
            coherence = saturate(length(axis));
            if (coherence > 0.025) {
                let angle = 0.5 * atan2(axis.y, axis.x);
                strand_axis = vec2<f32>(cos(angle), sin(angle));
            }
        }
        if (ribbed) {
            let fade = 1.0 - smoothstep(0.16, 0.58, uv_fw.x * wale);
            n_pert.x += 0.25 * sin(in.uv.x * wale * TAU) * fade;
        }
        if (measured) {
            coherence *= 1.0 - twist.y;
            let c = cos(twist.z);
            let s = sin(twist.z);
            n_pert = mat2x2<f32>(vec2<f32>(c,s),vec2<f32>(-s,c)) * n_pert;
            // Transform slopes by inverse transpose and yarn directions by F.
            let nx = n_pert.x / strain.x;
            let ny = (n_pert.y - strain.y * strain.z * nx) * strain.x / strain.w;
            n_pert = clamp(vec2<f32>(nx, ny), vec2<f32>(-2.0), vec2<f32>(2.0));
            strand_axis = normalize(vec2<f32>(
                strain.x * strand_axis.x + strain.y * strain.z * strand_axis.y,
                strain.w / strain.x * strand_axis.y));
        }
    } else if (weave_type == 2u) {
        let lambda = clamp(select(stretch, sqrt(strain.w), measured), 0.75, 2.5);
        let sx = max(floor(u.fabric.z + 0.5), 4.0);
        let sy = max(floor(u.fabric.w + 0.5), 4.0);

        let c1 = in.uv.x * sx + in.uv.y * sy;
        let c2 = in.uv.x * sx - in.uv.y * sy;
        let d1 = abs(fract(c1) - 0.5);
        let d2 = abs(fract(c2) - 0.5);
        let f_diag = uv_fw.x * sx + uv_fw.y * sy;
        if (use_filaments) { tilt = filament_tilt(in.uv * vec2<f32>(sx, sy), f_diag); }

        var rope_half = 0.082 / sqrt(lambda);
        var phys_cover = 0.0;
        var has_phys_cover = false;
        if (measured && u.winding[0].x > 0.0) {
            let f = clamp((sqrt(strain.w) - 0.75) * 4.0, 0.0, 8.0);
            let i = u32(f);
            let twist = mix(u.winding[i], u.winding[min(i + 1u, 8u)], fract(f));
            winding_roughness = 0.12 * twist.w;
            coherence *= 1.0 - twist.y;
            phys_cover = clamp(1.0 - exp(-twist.x / stretch), 0.10, 0.85);
            rope_half = clamp(0.082 * mix(0.65, 1.65, phys_cover) / sqrt(lambda), 0.035, 0.22);
            has_phys_cover = true;
        }
        let aa = max(f_diag * 0.75, 0.018);
        let r1 = 1.0 - smoothstep(rope_half - aa, rope_half + aa, d1);
        let r2 = 1.0 - smoothstep(rope_half - aa, rope_half + aa, d2);
        let rope = max(r1, r2);

        let knot_dist = length(vec2<f32>(d1, d2));
        let knot_aa = max(f_diag * 0.75, 0.016);
        let knot = 1.0 - smoothstep(0.085 - knot_aa, 0.135 + knot_aa, knot_dist);
        let combined = clamp(max(rope, knot), 0.0, 1.0);

        let far_fade = smoothstep(0.24, 0.78, f_diag);
        let base_avg_density = clamp(rope_half * 4.4, 0.22, 0.42);
        let avg_density = select(base_avg_density, clamp(mix(rope_half * 4.4, phys_cover, 0.55), 0.12, 0.78), has_phys_cover);
        weave_alpha = mix(combined, avg_density, far_fade);
        cutout_alpha = weave_alpha;

        let a = fract(c1) - 0.5;
        let b = fract(c2) - 0.5;
        let sa = clamp(a / rope_half, -1.0, 1.0) * r1;
        let sb = clamp(b / rope_half, -1.0, 1.0) * r2;
        strand_axis = normalize(vec2<f32>(sy * lambda, select(sx, -sx, d1 < d2)));
        coherence = (1.0 - knot) * (1.0 - far_fade);
        let knot_bump = 2.0 * vec2<f32>(a + b, a - b) * knot;
        n_pert = (0.44 * vec2<f32>(sa + sb, sa - sb) + knot_bump) * (1.0 - far_fade);
        if (measured) {
            let nx = n_pert.x / strain.x;
            let ny = (n_pert.y - strain.y * strain.z * nx) * strain.x / strain.w;
            n_pert = clamp(vec2<f32>(nx, ny), vec2<f32>(-2.0), vec2<f32>(2.0));
            strand_axis = normalize(vec2<f32>(
                strain.x * strand_axis.x + strain.y * strain.z * strand_axis.y,
                strain.w / strain.x * strand_axis.y));
        }
        knot_highlight = knot * (1.0 - far_fade);
        denier = max(denier, 128.0 * weave_alpha + 45.0 * knot_highlight);
    } else {
        let v_freq = max(u.fabric.zw, vec2<f32>(16.0));
        let f_rate = max(uv_fw.x * v_freq.x, uv_fw.y * v_freq.y);
        let aa_fade = 1.0 - smoothstep(0.20, 0.65, f_rate);
        let fx = sin(in.uv.x * floor(v_freq.x + 0.5) * TAU);
        let fy = sin(in.uv.y * floor(v_freq.y + 0.5) * TAU);
        n_pert = vec2<f32>(fx * 0.10, fy * 0.10) * aa_fade;
        silk = 1.0 - macro_weight * 0.35;
        var vel_tau = 0.048 * denier;
        if (measured && u.winding[0].x > 0.0) {
            let f = clamp((sqrt(strain.w) - 0.75) * 4.0, 0.0, 8.0);
            let i = u32(f);
            let twist = mix(u.winding[i], u.winding[min(i + 1u, 8u)], fract(f));
            winding_roughness = 0.12 * twist.w;
            coherence *= 1.0 - twist.y;
            vel_tau = max(twist.x, 0.042 * denier);
        }
        let cover_stretch = mix(mix(stretch, smooth_area, silk), min(in.stretch, 1.08), 1.0 - smoothstep(0.030, 0.072, in.s_param));
        let base_cover = clamp(1.0 - exp(-vel_tau / max(cover_stretch, 0.72)), 0.58, 0.992);
        let oblique_cover = 1.0 - safe_pow(max(1.0 - base_cover, 1e-4), 1.0 / safe_pow(max(ndotv_geo, 0.09), 1.05));
        let loop_side_cover = mix(base_cover, 1.0, safe_pow(1.0 - clamp(ndotv_geo, 0.0, 1.0), 1.25) * 0.88);
        let projected_cover = mix(base_cover, max(oblique_cover, loop_side_cover), silk);
        weave_alpha = projected_cover;
        strand_mass = 1.0 / max(0.01, base_cover);
    }

    // Procedural patterns & structural knit layers (stripes, dots, argyle, hearts, jacquard, eyelet lace).
    let pose_wr = eval_pose_wrinkles(in.uv, in.s_param, knee_flex_leg, ankle_dorsi_leg, ankle_plantar_leg, uv_fw);
    n_pert *= u.top_dye.w * (1.0 + 0.24 * grain) * u.highlight.y;
    n_pert.y += pose_wr.x;
    n_pert.x += pose_wr.y;
    denier *= 1.0 + pose_wr.z * 0.45;
    var pat = 0.0;
    if (pattern_type == 5u) {
        let jac = eval_diamond_jacquard(in.uv, uv_fw, pattern_scale);
        let pat_eff = jac.x * pattern_opacity;
        if (pat_eff > 0.001) {
            denier *= 1.0 + 0.90 * pat_eff;
            weave_alpha = clamp(weave_alpha + max(0.86 - weave_alpha, 0.0) * pat_eff * 0.65, 0.0, 1.0);
            n_pert += jac.yz * pattern_opacity * 0.36;
            yarn = mix(yarn, u.motif_dye.rgb, pat_eff * 0.18);
        }
    } else if (pattern_type == 6u) {
        let lace = eval_eyelet_lace(in.uv, uv_fw, pattern_scale, stretch, u.motif_dye.w, macro_weight);
        if (pattern_opacity > 0.001) {
            in_eyelet_lace = true;
            let op = saturate(pattern_opacity);
            let target_cov = clamp(lace.x * (0.28 + 0.72 * max(weave_alpha, 0.55)), 0.0, 1.0);
            weave_alpha = mix(weave_alpha, target_cov, op);
            cutout_alpha = mix(1.0, lace.x, op);
            denier = max(denier, 95.0 * lace.x * op);
            n_pert += lace.yz * op * 0.44;
        }
    } else {
        pat = eval_pattern(pattern_type, in.uv, uv_fw, pattern_scale) * pattern_opacity;
        if (pat > 0.001) {
            yarn = mix(yarn, u.motif_dye.rgb, pat);
            denier = max(denier, mix(denier, 125.0, pat));
            weave_alpha = max(weave_alpha, mix(weave_alpha, 0.98, pat));
            if (weave_type == 2u) {
                cutout_alpha = max(cutout_alpha, pat);
            }
        }
    }

    // Procedural Runs / Ladders (snapped wales showing sheer skin + gathered edges).
    let run_info = eval_runs(in.uv, in.s_param, damage_runs, damage_seed);
    let ladder_open = run_info.x;
    let ladder_rungs = run_info.y;
    let ladder_edge = run_info.z;

    if (ladder_open > 0.01) {
        let remain = mix(1.0, 0.08 + 0.55 * ladder_rungs, ladder_open);
        weave_alpha *= remain;
        denier *= mix(1.0, 0.14 + 0.62 * ladder_rungs, ladder_open);
        if (weave_type == 2u) {
            cutout_alpha *= remain;
        }
    }
    if (ladder_edge > 0.01) {
        denier += 46.0 * ladder_edge;
        weave_alpha = max(weave_alpha, 0.85 * ladder_edge);
        n_pert.x += 0.30 * ladder_edge;
        if (weave_type == 2u) {
            cutout_alpha = max(cutout_alpha, 0.9 * ladder_edge);
        }
    }

    // Wrap-safe U coordinate for reinforcement masks & back seam across UV seams (u = 0 / 1).
    let u_wrap = fract(in.uv.x);

    // Feathered anatomical shadow-reinforcement zones (toe, teardrop heel, control-top waistband).
    let craft_fade = 1.0 - smoothstep(0.18, 0.60, max(uv_fw.x, uv_fw.y) * 90.0);
    var reinf_mask_max = 0.0;
    if (reinf_toe) {
        let toe_s = 1.0 - smoothstep(0.020, 0.056, in.s_param);
        let toe_front = mix(0.45, 1.0, smoothstep(-0.35, 0.25, cos(u_wrap * TAU)));
        let toe_mask = toe_s * toe_front;
        if (toe_mask > 0.001) {
            denier = mix(denier, max(denier * 1.55, 42.0), toe_mask);
            weave_alpha = mix(weave_alpha, max(weave_alpha, 0.88), toe_mask);
            cutout_alpha = max(cutout_alpha, toe_mask);
            reinf_mask_max = max(reinf_mask_max, toe_mask);
        }
        // Run-guard transition border rib & horizontal toe-linking seam along pillow closure.
        let toe_border = exp(-sqr((in.s_param - 0.044) / 0.0045)) * toe_front;
        let toe_seam = 1.0 - smoothstep(0.002, 0.011, in.s_param);
        if (toe_border > 0.01 || toe_seam > 0.01) {
            let stitch_fade = 1.0 - smoothstep(0.18, 0.50, s_fw * 280.0);
            let stitches = sin(in.s_param * 280.0 * TAU) * stitch_fade;
            n_pert.y += (toe_border * 0.28 + toe_seam * (0.22 + stitches * 0.16)) * craft_fade;
        }
    }
    if (reinf_heel) {
        let heel_w = mix(0.16, 0.075, clamp((in.s_param - 0.025) / 0.075, 0.0, 1.0));
        let d_heel = length(vec2<f32>(abs(u_wrap - 0.5) / heel_w, (in.s_param - 0.052) / 0.044));
        let heel_mask = 1.0 - smoothstep(0.62, 1.02, d_heel);
        if (heel_mask > 0.001) {
            denier = mix(denier, max(denier * 1.50, 40.0), heel_mask);
            weave_alpha = mix(weave_alpha, max(weave_alpha, 0.86), heel_mask);
            cutout_alpha = max(cutout_alpha, heel_mask);
            reinf_mask_max = max(reinf_mask_max, heel_mask);
            // Micro-ribbed heel-pocket texture & teardrop gore-line transition.
            let gore = exp(-sqr((d_heel - 0.80) / 0.11));
            let rib_fade = 1.0 - smoothstep(0.18, 0.50, uv_fw.x * 120.0);
            let rib = sin(u_wrap * 120.0 * TAU) * rib_fade * 0.09 * heel_mask;
            n_pert.x += (rib + select(0.18, -0.18, u_wrap < 0.5) * gore) * craft_fade;
            n_pert.y += gore * 0.16 * craft_fade;
        }
    }
    if (reinf_gusset) {
        let gusset_mask = smoothstep(0.905, 0.965, in.s_param);
        if (gusset_mask > 0.001) {
            denier = mix(denier, max(denier * 1.48, 38.0), gusset_mask);
            weave_alpha = mix(weave_alpha, max(weave_alpha, 0.84), gusset_mask);
            cutout_alpha = max(cutout_alpha, gusset_mask);
            reinf_mask_max = max(reinf_mask_max, gusset_mask);
        }

        // Studio-only micro-normal detail; the material mask matches the baker.
        let s_seam = 0.912 + 0.014 * cos(u_wrap * 2.0 * TAU);
        let seam_rib = smoothstep(s_seam - 0.012, s_seam + 0.030, in.s_param);
        let border = exp(-sqr((in.s_param - s_seam) / 0.006));
        let rib_fade = 1.0 - smoothstep(0.18, 0.50, uv_fw.x * 160.0);
        n_pert.x += sin(u_wrap * 160.0 * TAU) * rib_fade * 0.08 * seam_rib * craft_fade;
        n_pert.y += (s_seam - in.s_param) * 28.0 * border * craft_fade;
    }
    if (reinf_mask_max > 0.65) {
        in_solid_region = true;
    }

    // Back seam (u = 0.5).
    if (back_seam) {
        let ds = abs(u_wrap - 0.5);
        let seam_aa = max(uv_fw.x * 0.9, 0.0022);
        let seam = 1.0 - smoothstep(0.0045 - seam_aa, 0.0055 + seam_aa, ds);
        denier += 110.0 * seam;
        weave_alpha = max(weave_alpha, 0.98 * seam);
        n_pert.x += select(0.45, -0.45, u_wrap < 0.5) * seam;
        if (seam > 0.05) {
            cutout_alpha = max(cutout_alpha, seam);
            in_solid_region = true;
        }
    }

    // Top welt & multi-motif scalloped lace cuff.
    if (has_welt && in.s_param > (s_end - welt_h) && in.s_param <= s_end + 0.002) {
        if (lace_welt) {
            let l = eval_lace(in.uv.x, in.s_param, s_end, welt_h, uv_fw);
            in_lace_region = true;
            cutout_alpha = max(l.x, weave_alpha * 0.12);
            weave_alpha = max(l.x, weave_alpha * 0.16);
            denier = max(denier, 128.0 * l.x);
            n_pert.y += l.y * 0.40;
            silicone_band = l.z;
            if (l.x > 0.05) {
                in_solid_region = true;
            }
        } else {
            denier = max(denier * 2.3, 120.0);
            weave_alpha = max(weave_alpha, 0.96);
            cutout_alpha = 1.0;
            in_solid_region = true;
            // Knitted elastic cuff edge bevel normals at upper rim and lower hem.
            let t_top = (s_end - in.s_param) / max(welt_h, 0.001);
            let bevel_top = exp(-sqr((t_top - 0.08) / 0.09)) * 0.42;
            let bevel_bot = -exp(-sqr((t_top - 0.92) / 0.09)) * 0.36;
            n_pert.y += bevel_top + bevel_bot;
        }
    }

    // Welt feather edge at the very top rim.
    var top_feather = 1.0;
    if (has_welt) {
        top_feather = 1.0 - smoothstep(s_end - 0.0035, s_end + 0.001, in.s_param);
    }

    if ((weave_type == 2u || in_lace_region || in_eyelet_lace) && !in_solid_region && cutout_alpha < 0.025) {
        discard;
    }

    // Perturbed world-space normal via tangent frame (t_dir = circumferential, b_dir = vertical).
    let t_dir = normalize(in.tangent.xyz);
    let b_dir = normalize(cross(n_geo, t_dir)) * in.tangent.w;
    let n = normalize(n_geo + t_dir * n_pert.x * 0.34 + b_dir * n_pert.y * 0.34);
    let strand = t_dir * strand_axis.x + b_dir * strand_axis.y;
    let fiber_t = normalize(cross(strand, n));
    let fiber_b = cross(n, fiber_t);
    let ndotv = max(dot(n, v_dir), 0.03);

    // Subtle skin contact darkening right underneath the welt cuff edge.
    var under_welt_shadow = 1.0;
    if (has_welt && in.s_param > (s_end - welt_h - 0.03) && in.s_param < s_end) {
        let near_edge = 1.0 - smoothstep(0.0, 0.028, abs(in.s_param - (s_end - welt_h)));
        under_welt_shadow = mix(1.0, 0.84, near_edge);
    }

    // 1. Exact same studio-lit skin color inside stocking pass (no grey muddy blending!).
    // Attenuate only transmitted skin, leaving yarn reflection and baked AO alone.
    let air = max(0.0, in.gap);
    let penumbra = 1.0 - 0.14 * smoothstep(0.0, 0.003, air) * (1.0 - ndotv_geo);
    let skin_lit = penumbra * eval_studio_skin(n_geo, v_dir, in.world_pos - air * n_geo, in.rest_pos, in.s_param, skin_lin, style, rig, under_welt_shadow);

    // 2. Beer-Lambert attenuation uses the garment angle, not the shading normal.
    // Blend toward smooth anatomical rest area ratio at far distance to keep real
    // ankle -> calf -> thigh tonal separation without flat-triangle dpdx/dpdy faceting.
    // On the horizontal forefoot/toe-box cap, blend out foreshortened cylindrical UV strain.
    let foot_blend = 1.0 - smoothstep(0.030, 0.072, in.s_param);
    let eff_stretch = mix(mix(stretch, smooth_area, silk), min(in.stretch, 1.08), foot_blend);
    let k = max(u.pbr_ext.y, 0.015);
    let beta = max(u.pbr_ext.z, 0.5);
    let eff_beta = mix(beta, beta * 1.48, silk);
    let silk_density = mix(1.0, 1.28, silk * (1.0 - select(max(pat, reinf_mask_max), 1.0, in_solid_region || in_lace_region)));
    let eff_thick = (k * denier * silk_density) / (safe_pow(eff_stretch, stretch_power) * safe_pow(max(ndotv_geo, 0.09), eff_beta));
    // Dense overlays bridge holes and do not inherit the empty yarn path.
    let overlay = select(max(pat, reinf_mask_max), 1.0, in_solid_region || in_lace_region);
    let path = mix(strand_mass, 1.0, overlay);
    var transmittance = 1.0 - (1.0 - exp(-eff_thick * path)) * weave_alpha;
    let filament_weight = select(0.0, saturate(1.0 - overlay) * (1.0 - saturate(ladder_open)), use_filaments);
    let use_bundle = (u.extra_flags.w & BUNDLE_ACTIVE) != 0u;
    var filter_data = vec3<f32>(0.0);
    if (use_bundle && use_filaments && weave_type <= 1u && any(u.pbr_controls.yz > vec2<f32>(0.0))) {
        filter_data = vec3<f32>(u.pbr_controls.yz, stitch_signal(in.uv * u.fabric.zw, cell_dx, cell_dy));
    }
    var budget = vec4<f32>(0.0);
    let tau = k * denier * path / safe_pow(eff_stretch, stretch_power);
    if (filament_weight > 0.0) {
        let eta = max(u.pbr_spec.w, 1.0);
        let mu_t = sqrt(max(1e-6, 1.0 - (1.0 - ndotv_geo * ndotv_geo) / (eta * eta)));
        let tau_view = eff_thick * path * mu_t;
        budget = filament_budget(weave_alpha, tau_view, ndotv_geo, u.pbr_spec.w);
        if (use_bundle) {
            budget = filtered_budget(u.groups, fiber_b, n, v_dir, weave_alpha, tau_view, ndotv_geo, u.pbr_spec.w, filter_data);
        }
        transmittance = mix(transmittance, budget.x + budget.y, filament_weight);
    }

    // The cutout already blends with the body in the framebuffer.
    if ((weave_type == 2u || in_lace_region || in_eyelet_lace) && !in_solid_region) {
        transmittance = exp(-eff_thick);
    }
    if (ladder_open > 0.01) {
        transmittance = mix(transmittance, 0.96 - 0.38 * ladder_rungs, ladder_open);
    }

    // Realistic dye tinting on transmitted skin (dark nylon tints skin smoky charcoal).
    // Open pores transmit unfiltered skin light. Tint only the part
    // transmitted through nylon, not the uncovered fraction.
    let through_fiber = max(0.0, transmittance - (1.0 - weave_alpha));
    let tint_fraction = through_fiber / max(transmittance, 0.001);
    let tint = mix(0.86, 0.86 * tint_fraction, select(0.0, 1.0, plain));
    let dye_tint = mix(vec3<f32>(1.0), yarn, tint);
    let legacy_transmission = mix(dye_tint, vec3<f32>(1.0), transmittance) * transmittance;
    let yarn_luma_pre = dot(yarn, vec3<f32>(0.2126, 0.7152, 0.0722));
    let warm_shift = mix(vec3<f32>(1.06, 0.96, 0.88), vec3<f32>(1.0), smoothstep(0.05, 0.25, yarn_luma_pre));
    let spectral_t = safe_pow3(max(yarn, vec3<f32>(0.015)), vec3<f32>(0.52 * (1.0 - transmittance)));
    let dyed = saturate(mix(vec3<f32>(1.0), yarn * warm_shift, 0.78 * (1.0 - transmittance)) * mix(vec3<f32>(1.0), spectral_t, 0.32));
    let use_scene_bg = ext.shadow_params.z > 0.5;
    let bg_dims = vec2<i32>(textureDimensions(scene_bg));
    var frost_radius_px = 0.0;
    if (use_scene_bg && style == 0u && weave_type != 2u && !in_lace_region && !in_eyelet_lace && ladder_open < 0.05) {
        let matte_frost = smoothstep(22.0, 90.0, denier) * (1.0 - oiliness * 0.72) * weave_alpha * 1.45;
        let gap_frost = smoothstep(0.0004, 0.006, air) * 2.8;
        let cam_dist = max(length(u.camera_pos.xyz - in.world_pos), 0.25);
        frost_radius_px = clamp((matte_frost + gap_frost) * clamp(1.1 / cam_dist, 0.45, 2.0), 0.0, 3.8);
    }
    let bg_hdr = sample_scene_bg_frosted(in.clip_pos.xy, bg_dims, frost_radius_px) * penumbra;
    let trans_source = select(skin_lit, bg_hdr, use_scene_bg);
    let transmitted_light = trans_source
        * mix(legacy_transmission, vec3<f32>(budget.x) + budget.y * dyed, filament_weight);

    // 3. Unified OpenPBR Surface BRDF Evaluation.
    let base_diff_rough = u.pbr_spec.x;
    // Fold the variance of unresolved fiber normals into the highlight
    // width so the relief control still works without resolving stitches.
    let fiber_variance = silk * (1.0 - overlay) * sqr(0.14 * u.top_dye.w) / stretch;
    let local_rough = textile_roughness(u.pbr_spec.y, tension, grain, winding_roughness,
                                        weave_alpha, pat, fiber_variance);
    let spec_rough = mix(clamp(u.pbr_spec.y, 0.12, 0.92), local_rough, u.highlight.z);
    // Preserve the automatic shape of the coat even with an edited primary.
    let auto_base = u.pbr_controls.w;
    var retained_rough = local_rough;
    if (auto_base != u.pbr_spec.y) {
        retained_rough = textile_roughness(auto_base, tension, grain, winding_roughness,
                                           weave_alpha, pat, fiber_variance);
    }
    let shared_strip = u.highlight.z == 1.0 && auto_base == u.pbr_spec.y;
    let filtered_aniso = u.pbr_spec.z * (0.48 + 0.52 * coherence);
    let manual_aniso = u.highlight.w > 0.5;
    let spec_aniso = select(min(0.95, filtered_aniso + 0.16 * tension), filtered_aniso, manual_aniso);
    // Rotate only the primary reflection frame. Keep transmission and coat in the fabric frame.
    let cs = cos(u.highlight.x);
    let sn = sin(u.highlight.x);
    let main_t = cs * fiber_t + sn * fiber_b;
    let main_b = cs * fiber_b - sn * fiber_t;
    let directional_weight = filament_weight * select(1.0, u.pbr_spec.z, manual_aniso);
    let spec_ior = u.pbr_spec.w;
    let specular_weight = u.pbr_controls.x;
    let coat_weight = clamp(u.pbr_coat.x + silicone_band * 0.45, 0.0, 1.0);
    let coat_rough = u.pbr_coat.y * (1.04 - 0.22 * tension);
    let coat_darkening = u.pbr_coat.z;
    let coat_ior = u.pbr_coat.w;
    let fuzz_color = u.pbr_fuzz.rgb + 0.45 * (yarn - u.base_color.rgb);
    let fuzz_weight = clamp(u.pbr_fuzz.w * (1.0 - 0.32 * tension), 0.0, 1.0);
    let fuzz_rough = u.pbr_ext.x;

    let spec_f0 = sqr((spec_ior - 1.0) / (spec_ior + 1.0));
    let coat_f0 = sqr((coat_ior - 1.0) / (coat_ior + 1.0));

    // OpenPBR physical coat darkening: internal reflection darkens base albedo beneath dielectric coat.
    let base_color_darkened = clamp(safe_pow3(yarn, vec3<f32>(1.85)) * 0.88, vec3<f32>(0.0), vec3<f32>(1.0));
    let coat_darken_tint = mix(
        vec3<f32>(1.0),
        base_color_darkened / max(yarn, vec3<f32>(0.01)),
        clamp(coat_weight * coat_darkening, 0.0, 1.0),
    );
    let contact = 1.0 - 0.14 * smoothstep(1.4, 3.2, strand_mass) * (1.0 - overlay);
    let coated_yarn = yarn * coat_darken_tint * contact;

    // Fujii Oren-Nayar rough diffuse driven by base_diffuse_roughness.
    let shadow_s = eval_shadow(in.world_pos, n_geo);
    let diff_k = max(dot(n, rig.l_key), 0.0) * shadow_s;
    let on_k = eval_oren_nayar_fujii(n, v_dir, rig.l_key, base_diff_rough) * shadow_s;
    let on_f = eval_oren_nayar_fujii(n, v_dir, rig.l_fill, base_diff_rough);
    let hemi = n.y * 0.5 + 0.5;
    let ibl_diff_s = sample_ibl_diffuse(n);
    let ambient = mix(mix(rig.ambient_ground, rig.ambient_sky, hemi), ibl_diff_s * 0.58, ext.fx_params.w * 0.45);
    let wrap_k = clamp((dot(n, rig.l_key) + 0.35) / 1.35, 0.0, 1.0);
    let sss_term = max(wrap_k - max(dot(n, rig.l_key), 0.0), 0.0) * mix(0.45, 1.0, shadow_s);

    let h_k = normalize(rig.l_key + v_dir);
    let ndoth = max(dot(n, h_k), 0.0);
    let rim = safe_pow(1.0 - ndotv, 2.5) * max(dot(n, rig.l_rim) * 0.5 + 0.5, 0.12) * rig.rim_boost;
    let r_dir = reflect(-v_dir, n);

    // No fiber glints in a resolved pore. The fishnet and lace passes
    // already apply geometric coverage during framebuffer compositing.
    let surface_cover = select(weave_alpha, 1.0, weave_type == 2u || in_lace_region || in_eyelet_lace);
    let yarn_cover = clamp(1.0 - transmittance - budget.z * filament_weight, 0.0, 1.0);
    let yarn_luma = dot(yarn, vec3<f32>(0.2126, 0.7152, 0.0722));
    let inter_ao = eval_inter_leg_ao(in.world_pos, in.rest_pos, n_geo);
    let dark_rim_scale = mix(0.38, 1.0, smoothstep(0.04, 0.42, yarn_luma));
    var lit_composite = vec3<f32>(0.0);

    if (style == 0u) {
        // Photoreal PBR (OpenPBR 1.0): Oren-Nayar diffuse + Aniso GGX + strip softbox + coat + Charlie fuzz.
        // Respect matte low-oil yarns even under tension so high-stretch thighs stay velvety.
        let matte_floor = mix(0.12, 0.58, oiliness) + 0.24 * sheen;
        let max_luster = mix(0.26 + 0.44 * sheen, 1.0, smoothstep(0.06, 0.65, oiliness));
        let tension_luster = clamp(mix(matte_floor, max_luster, smoothstep(0.12, 0.80, tension)), 0.10, 1.0);
        var spec_k = eval_ggx_aniso(n, main_t, main_b, v_dir, rig.l_key, spec_rough, spec_aniso, spec_f0) * tension_luster;
        var spec_f = eval_ggx_aniso(n, main_t, main_b, v_dir, rig.l_fill, spec_rough, spec_aniso, spec_f0) * tension_luster;
        if (filament_weight > 0.0) {
            let axis = normalize(main_b + tilt * main_t);
            let spread = 0.24 * (1.0 - coherence) + winding_roughness + 0.12 * (1.0 - spec_aniso)
                + 0.18 * (1.0 - tension) * (1.0 - oiliness);
            if (use_bundle) {
                let k_bundle = filtered_lobe(u.groups, main_b, n, v_dir, rig.l_key, spec_rough, spread, tau, spec_ior, filter_data);
                let f_bundle = filtered_lobe(u.groups, main_b, n, v_dir, rig.l_fill, spec_rough, spread, tau, spec_ior, filter_data);
                spec_k = mix(spec_k, k_bundle * tension_luster, directional_weight);
                spec_f = mix(spec_f, f_bundle * tension_luster, directional_weight);
            } else {
                let fk = filament_budget(1.0, tau, dot(n_geo, rig.l_key), spec_ior).z;
                let ff = filament_budget(1.0, tau, dot(n_geo, rig.l_fill), spec_ior).z;
                // surface_cover is applied once at composite time.
                spec_k = mix(spec_k, fk * filament_lobe(n, axis, v_dir, rig.l_key, spec_rough, spread) * tension_luster, directional_weight);
                spec_f = mix(spec_f, ff * filament_lobe(n, axis, v_dir, rig.l_fill, spec_rough, spread) * tension_luster, directional_weight);
            }
        }
        spec_k *= specular_weight;
        spec_f *= specular_weight;
        let coat_k = eval_ggx_aniso(n, fiber_t, fiber_b, v_dir, rig.l_key, coat_rough, 0.25, coat_f0) * coat_weight;

        // Keep the retained coating strip in the legacy automatic shape.
        // Only the primary strip widens or narrows with roughness variation.
        let satin = silk * (1.0 - overlay) * sheen * (1.0 - 0.25 * tension);
        let base_width = mix(0.16, 0.095, tension) + 0.14 * satin;
        let fiber_width = 0.65 * fiber_variance;
        let main_width = base_width + fiber_width * u.highlight.z;
        let auto_width = base_width + fiber_width;
        let main_strip = StripShape(vec2<f32>(main_width, main_width * 0.85),
                                   mix(spec_rough, coat_rough, coat_weight * 0.65));
        let retained_strip = StripShape(vec2<f32>(auto_width, auto_width * 0.85),
                                       mix(retained_rough, coat_rough, coat_weight * 0.65));
        let legacy_strip_gain = mix(0.015, 0.16, coat_weight * 0.70 + oiliness * 0.30)
            + 0.22 * satin * (0.30 + 0.70 * oiliness);
        let coat_strip_gain = (0.16 - 0.015) * 0.70 * coat_weight;
        let strip_energy = eval_weighted_strip_pair(r_dir, n, v_dir, rig, main_strip, retained_strip,
                                                   legacy_strip_gain, coat_strip_gain, specular_weight, shared_strip)
            * mix(0.28, 1.0, yarn_cover)
            * tension_luster;

        // Top-layer Zeltner/Charlie fuzz sheen (keep deep black grazing edges dark, light velvet powdery).
        let fuzz_k = eval_charlie_fuzz(n, v_dir, rig.l_key, fuzz_rough);
        let fuzz_rim = safe_pow(1.0 - ndotv, 2.8) * mix(0.35, 1.0, fuzz_rough);
        let eff_fuzz_col = mix(coated_yarn * 1.35 + vec3<f32>(0.015), fuzz_color, smoothstep(0.05, 0.32, yarn_luma));
        let fuzz_energy = eff_fuzz_col * fuzz_weight * (rig.c_key * fuzz_k * 0.35 + rig.c_rim * fuzz_rim * 0.22) * yarn_cover;

        // Kubelka-Munk two-stream skin<->fabric inter-reflection & light matte velvet veil scattering.
        let r_fabric = clamp(coated_yarn * yarn_cover * 0.55, vec3<f32>(0.0), vec3<f32>(0.68));
        let inter_refl = trans_source * (r_fabric * 0.36 * transmittance) / max(vec3<f32>(1.0) - r_fabric * 0.55, vec3<f32>(0.25));
        let velvet_veil_w = smoothstep(0.12, 0.55, yarn_luma) * (1.0 - oiliness) * (0.35 + 0.65 * base_diff_rough);
        let skin_luma = dot(trans_source, vec3<f32>(0.2126, 0.7152, 0.0722));
        let veil_scatter = coated_yarn * (vec3<f32>(skin_luma) * 0.26 + trans_source * 0.14) * yarn_cover * velvet_veil_w;

        let sss_bleed = skin_lin * vec3<f32>(1.08, 0.48, 0.30) * rig.c_key * sss_term * transmittance * 0.22;
        let light_glow = yarn * skin_lit * sss_term * 0.24 * smoothstep(0.45, 0.85, yarn_luma) * yarn_cover;
        let glint_k = eval_filament_glint(
            glint_cell, n, fiber_t, fiber_b, v_dir, rig.l_key, glint_footprint,
            macro_weight, sheen, oiliness, u.skin_color.w,
        ) + 0.55 * eval_filament_glint(
            glint_cell, n, fiber_t, fiber_b, v_dir, rig.l_fill, glint_footprint,
            macro_weight, sheen, oiliness, u.skin_color.w,
        );
        let extra_spec = safe_pow(ndoth, 56.0) * (silicone_band * 0.18 + knot_highlight * 0.24)
            + glint_k * 1.25 * specular_weight;

        let direct_yarn = coated_yarn * (ambient + rig.c_key * on_k * 0.76 + rig.c_fill * on_f * 0.34)
            * mix(1.0, inter_ao, 0.75) * rig.exposure;
        let ibl_fres = spec_f0 + (max(1.0 - spec_rough, spec_f0) - spec_f0) * safe_pow(1.0 - ndotv, 5.0);
        let ibl_dark_damp = mix(0.45, 1.0, smoothstep(0.05, 0.35, yarn_luma));
        let matte_spec_damp = mix(0.24, 1.0, smoothstep(0.0, 0.45, oiliness + sheen * 0.45));
        let main_ibl = sample_ibl_specular(r_dir, spec_rough) * ibl_fres * 0.28 * specular_weight;
        let coat_ibl = sample_ibl_specular(r_dir, coat_rough) * coat_f0 * coat_weight * 0.45;
        let ibl_spec = (main_ibl + coat_ibl)
            * ext.fx_params.w * mix(0.28, 1.0, yarn_cover) * ibl_dark_damp * matte_spec_damp * tension_luster;
        let spec_total = (
            rig.c_key * shadow_s * (spec_k * 0.85 + coat_k * 0.72 + extra_spec)
            + rig.c_fill * spec_f * 0.35
            + rig.c_rim * rim * rim_strength * 0.26 * dark_rim_scale
            + strip_energy
            + ibl_spec
            + fuzz_energy
        ) * rig.exposure;

        // A shading-only fold must not absorb the separately composited background.
        let fold_ao = select(pose_wr.w, 1.0, pre_posed);
        lit_composite = transmitted_light + inter_refl + veil_scatter
            + direct_yarn * yarn_cover * fold_ao + light_glow
            + (sss_bleed + spec_total * fold_ao) * surface_cover;
    } else if (style == 1u) {
        // Stylized PBR (OpenPBR 1.0 + sculpted satin ribbon + boosted rim silhouette).
        let spec_k = eval_ggx_aniso(n, main_t, main_b, v_dir, rig.l_key, spec_rough, spec_aniso, spec_f0) * specular_weight;
        let coat_k = eval_ggx_aniso(n, fiber_t, fiber_b, v_dir, rig.l_key, coat_rough, 0.22, coat_f0) * coat_weight;
        let band = smoothstep(1.0 - hi_width * 0.65, 1.0 - hi_width * 0.2, ndoth);
        let strip_widths = vec2<f32>(0.095, 0.085);
        let main_strip = StripShape(strip_widths, mix(spec_rough, coat_rough, coat_weight * 0.60));
        let retained_strip = StripShape(strip_widths, mix(retained_rough, coat_rough, coat_weight * 0.60));
        let coat_strip_gain = 0.28 * coat_weight;
        let strip_energy = eval_weighted_strip_pair(r_dir, n, v_dir, rig, main_strip, retained_strip,
                                                   0.16 + coat_strip_gain, coat_strip_gain,
                                                   specular_weight, shared_strip);

        let fuzz_k = eval_charlie_fuzz(n, v_dir, rig.l_key, fuzz_rough);
        let fuzz_rim = safe_pow(1.0 - ndotv, 2.6) * fuzz_weight;
        let fuzz_energy = fuzz_color * (rig.c_key * fuzz_k * 0.28 + rig.c_rim * fuzz_rim * 0.20) * yarn_cover;

        let extra_spec = safe_pow(ndoth, 34.0) * (silicone_band * 0.34 + knot_highlight * 0.24);
        let cover_s = smoothstep(0.06, 0.94, yarn_cover);

        let direct_yarn = coated_yarn * (ambient + rig.c_key * on_k * 0.76 + rig.c_fill * on_f * 0.36) * rig.exposure;
        let trans_s = trans_source * mix(dye_tint, vec3<f32>(1.0), 1.0 - cover_s) * (1.0 - cover_s);
        let spec_total = (
            rig.c_key * (band * 0.18 * specular_weight + spec_k * 0.65 + coat_k * 0.62 + extra_spec)
            + strip_energy
            + fuzz_energy
            + rig.c_rim * rim * rim_strength * 0.46
        ) * rig.exposure;

        lit_composite = trans_s + direct_yarn * cover_s + spec_total * surface_cover;
    } else {
        // Anime NPR: crisp stepped Fresnel sheer ramp, iconic vertical leg specular ribbon & cool shadow shift.
        let q_steps = max(npr_steps, 2.0);
        let scaled = yarn_cover * q_steps;
        let step_base = floor(scaled);
        let step_frac = smoothstep(0.36, 0.64, fract(scaled));
        let q_cov = clamp((step_base + step_frac) / q_steps, 0.0, 1.0);
        let cover_n = mix(yarn_cover, q_cov, 0.76);

        let cel = smoothstep(0.24, 0.30, diff_k);
        let shd_col = yarn * vec3<f32>(0.68, 0.64, 0.88) + vec3<f32>(0.015, 0.012, 0.032);
        // Keep bright white TopStripes legible without clipping under the Anime NPR lit ramp.
        let lit_gain = mix(1.24, 0.98, smoothstep(0.35, 0.85, yarn_luma));
        let lit_col = yarn * lit_gain + vec3<f32>(0.024, 0.020, 0.032) * (1.0 - smoothstep(0.45, 0.85, yarn_luma));
        let direct_yarn = mix(shd_col, lit_col, cel) * rig.exposure;

        // Crisp vertical anime leg ribbon attenuated gently over bright white stripes
        // and inside the TopStripes band so the dark gaps stay distinct and stripes stay crisp.
        var stripe_band_atten = 1.0;
        if (pattern_type == 1u && pattern_opacity > 0.001) {
            let band_top = s_end - welt_h * 0.55;
            let band_span = 0.135 / max(pattern_scale, 0.25);
            let t_band = (band_top - in.s_param) / max(band_span, 0.02);
            let in_band = smoothstep(-0.04, 0.06, t_band) * (1.0 - smoothstep(0.94, 1.04, t_band));
            stripe_band_atten = mix(1.0, 0.18, in_band * pattern_opacity);
        }
        let spec_atten = mix(1.0, 0.14, smoothstep(0.30, 0.78, yarn_luma)) * stripe_band_atten;
        let bh_n = dot(b_dir, h_k);
        let v_align = sqrt(max(1.0 - bh_n * bh_n, 0.0));
        let ridge = v_align * max(dot(n, v_dir), 0.0);
        let ribbon = smoothstep(0.84 - hi_width * 0.28, 0.865 - hi_width * 0.28, ridge);
        let crisp_hi = smoothstep(0.88 - hi_width * 0.22, 0.905 - hi_width * 0.22, ndoth);
        let ribbon_mask = max(ribbon * 0.88, crisp_hi) * spec_atten;

        let sb_l = eval_strip_softbox(r_dir, n, v_dir, rig.sb_left_dir, 0.14, 0.22);
        let anime_spec = (
            rig.c_key * (ribbon_mask * (0.28 + 0.36 * oiliness) + silicone_band * 0.12)
            + rig.sb_left_col * smoothstep(0.45, 0.68, sb_l) * 0.12 * spec_atten
            + rig.c_rim * rim * rim_strength * 0.48 * mix(1.0, 0.35, smoothstep(0.35, 0.85, yarn_luma))
        ) * rig.exposure;

        let trans_n = trans_source * mix(dye_tint, vec3<f32>(1.0), 1.0 - cover_n) * (1.0 - cover_n);
        lit_composite = trans_n + direct_yarn * cover_n + anime_spec * surface_cover;
    }

    // The scene snapshot has already been filtered by the yarn; blend only geometric coverage.
    var final_alpha = top_feather;
    if ((weave_type == 2u || in_lace_region || in_eyelet_lace) && !in_solid_region) {
        final_alpha *= clamp(cutout_alpha, 0.0, 1.0);
    }
    if (use_scene_bg && !is_backface && !in_solid_region && weave_type != 2u) {
        final_alpha *= smoothstep(0.0, 0.055, ndotv_geo);
    }
    if (use_scene_bg && is_backface && in.gap >= 0.0 && weave_type != 2u) {
        final_alpha *= smoothstep(0.06, 0.22, ndotv_geo);
    }

    return finish_output(lit_composite, final_alpha, encode_srgb);
}

// ── OpenPBR 1.0 Accessory & Hardware Pass ─────────────────────────────────────
// Shares `vs_main` (14-bone GPU LBS) and studio lighting rig with body/stocking.
// Uniform packing for accessories:
//   base_color = [albedo.r, albedo.g, albedo.b, base_metalness]
//   pbr_spec   = [base_diffuse_roughness, specular_roughness, specular_anisotropy, specular_ior]
//   pbr_coat   = [coat_weight, coat_roughness, coat_darkening, coat_ior]
//   pbr_fuzz   = [fuzz_r, fuzz_g, fuzz_b, fuzz_weight]
//   pbr_ext    = [fuzz_roughness, geometry_opacity, lace_mode, selected_highlight]
@fragment
fn fs_accessory(in: VertexOut) -> @location(0) vec4<f32> {
    let style = u.flags.y;
    let debug_view = u.flags.z;
    let encode_srgb = (u.flags.w & 128u) != 0u;
    let lighting_preset = u.extra_flags.y;

    let n_raw = normalize(in.normal);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let n = select(-n_raw, n_raw, dot(n_raw, v_dir) >= 0.0);
    let ndotv = max(dot(n, v_dir), 0.03);

    // Debug views consistent with stocking viewport.
    if (debug_view == 1u) {
        return finish_output(vec3<f32>(0.25, 0.72, 0.92), 1.0, encode_srgb);
    } else if (debug_view == 2u) {
        let cell = fract(in.uv * 8.0);
        let checker = select(0.28, 0.78, (cell.x < 0.5) != (cell.y < 0.5));
        return finish_output(vec3<f32>(checker, checker * 0.9, 1.0 - checker * 0.4), 1.0, encode_srgb);
    } else if (debug_view == 3u) {
        let grid = abs(fract(in.uv * 6.0 - 0.5) - 0.5) / max(fwidth(in.uv * 6.0), vec2<f32>(0.01));
        let wire = 1.0 - clamp(min(grid.x, grid.y), 0.0, 1.0);
        let col = mix(vec3<f32>(0.12, 0.14, 0.18), vec3<f32>(0.55, 0.85, 1.0), wire);
        return finish_output(col, 1.0, encode_srgb);
    }

    let albedo = clamp(u.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let metalness = clamp(u.base_color.w, 0.0, 1.0);
    let diff_rough = u.pbr_spec.x;
    let spec_rough = clamp(u.pbr_spec.y, 0.05, 0.96);
    let spec_aniso = u.pbr_spec.z;
    let spec_ior = max(u.pbr_spec.w, 1.1);
    let coat_weight = clamp(u.pbr_coat.x, 0.0, 1.0);
    let coat_rough = clamp(u.pbr_coat.y, 0.04, 0.90);
    let coat_darkening = u.pbr_coat.z;
    let coat_ior = max(u.pbr_coat.w, 1.1);
    let fuzz_color = u.pbr_fuzz.rgb;
    let fuzz_weight = clamp(u.pbr_fuzz.w, 0.0, 1.0);
    let fuzz_rough = u.pbr_ext.x;
    var alpha = clamp(u.pbr_ext.y, 0.05, 1.0);
    let lace_mode = u.pbr_ext.z > 0.5;
    let selected = u.pbr_ext.w > 0.5;

    // Delicate procedural eyelet lace cutout for LaceFrill / LaceRibbon materials.
    if (lace_mode) {
        let lu = fract(in.uv.x * 2.0);
        let lv = clamp(in.uv.y, 0.0, 1.0);
        let scallop_edge = 0.86 + 0.10 * sin(lu * TAU);
        let rim = smoothstep(0.0, 0.14, 1.0 - lv) * (1.0 - smoothstep(scallop_edge - 0.06, scallop_edge + 0.02, lv));
        let d_eye = length(vec2<f32>((lu - 0.5) * 1.4, (lv - 0.42) * 1.9));
        let d_dot = length(vec2<f32>((fract(lu + 0.5) - 0.5) * 1.8, (lv - 0.68) * 2.2));
        let hole = (1.0 - smoothstep(0.14, 0.21, d_eye)) + (1.0 - smoothstep(0.11, 0.17, d_dot));
        let band = smoothstep(0.0, 0.08, lv) * (1.0 - smoothstep(0.18, 0.26, lv));
        let lace_mask = clamp(max(band, rim * (1.0 - clamp(hole * 0.85, 0.0, 0.92))), 0.0, 1.0);
        if (lace_mask < 0.08) {
            discard;
        }
        alpha *= lace_mask;
    }

    let rig = get_studio_rig(lighting_preset);
    let t_dir = normalize(in.tangent.xyz - n * dot(in.tangent.xyz, n));
    let b_dir = normalize(cross(n, t_dir));
    let r_dir = reflect(-v_dir, n);

    let dielec_f0 = sqr((spec_ior - 1.0) / (spec_ior + 1.0));
    let coat_f0 = sqr((coat_ior - 1.0) / (coat_ior + 1.0));
    let f0_col = mix(vec3<f32>(dielec_f0), albedo, metalness);
    let diff_base = albedo * (1.0 - metalness);

    let base_dark = clamp(safe_pow3(diff_base, vec3<f32>(1.75)) * 0.90, vec3<f32>(0.0), vec3<f32>(1.0));
    let coat_tint = mix(vec3<f32>(1.0), base_dark / max(diff_base, vec3<f32>(0.01)), clamp(coat_weight * coat_darkening, 0.0, 1.0));
    let diffuse_albedo = diff_base * coat_tint;

    let shadow_a = eval_shadow(in.world_pos, n_raw);
    let diff_k = max(dot(n, rig.l_key), 0.0) * shadow_a;
    let on_k = eval_oren_nayar_fujii(n, v_dir, rig.l_key, diff_rough) * shadow_a;
    let on_f = eval_oren_nayar_fujii(n, v_dir, rig.l_fill, diff_rough);
    let hemi = n.y * 0.5 + 0.5;
    let ambient = mix(mix(rig.ambient_ground, rig.ambient_sky, hemi), sample_ibl_diffuse(n) * 0.58, ext.fx_params.w * 0.45);

    let spec_k = eval_ggx_aniso(n, t_dir, b_dir, v_dir, rig.l_key, spec_rough, spec_aniso, 1.0) * shadow_a;
    let spec_f = eval_ggx_aniso(n, t_dir, b_dir, v_dir, rig.l_fill, spec_rough, spec_aniso, 1.0);
    let coat_k = eval_ggx_aniso(n, t_dir, b_dir, v_dir, rig.l_key, coat_rough, 0.15, coat_f0) * coat_weight * shadow_a;

    // Conductor-tinted Fresnel for realistic gold, silver, rose gold, and gunmetal hardware.
    let fresnel = f0_col + (vec3<f32>(1.0) - f0_col) * safe_pow(1.0 - ndotv, 5.0);
    let sb_rough = mix(spec_rough, coat_rough, coat_weight * 0.45);
    let sb_l = eval_strip_softbox(r_dir, n, v_dir, rig.sb_left_dir, 0.16, sb_rough);
    let sb_r = eval_strip_softbox(r_dir, n, v_dir, rig.sb_right_dir, 0.14, sb_rough);
    let env_hemi = mix(rig.ambient_ground * 0.7, rig.ambient_sky * 1.65, r_dir.y * 0.5 + 0.5);
    let ibl_a = sample_ibl_specular(r_dir, sb_rough);
    let env_refl = mix(
        env_hemi * 0.48 + rig.sb_left_col * sb_l * 0.78 + rig.sb_right_col * sb_r * 0.65,
        ibl_a * 0.85,
        ext.fx_params.w * 0.55,
    ) * fresnel;

    let fuzz_k = eval_charlie_fuzz(n, v_dir, rig.l_key, fuzz_rough);
    let fuzz_rim = safe_pow(1.0 - ndotv, 2.7) * fuzz_weight;
    let fuzz_energy = fuzz_color * fuzz_weight * (rig.c_key * fuzz_k * 0.30 + rig.c_rim * fuzz_rim * 0.24);
    let rim = safe_pow(1.0 - ndotv, 2.6) * rig.rim_boost;

    var lit = vec3<f32>(0.0);
    if (style == 2u) {
        // Anime NPR cel ramp with crisp metallic accent.
        let cel = smoothstep(0.24, 0.30, diff_k);
        let shd = albedo * vec3<f32>(0.62, 0.60, 0.78);
        let hi_c = albedo * 1.15;
        let spec_band = smoothstep(0.55, 0.72, spec_k) * fresnel;
        lit = (mix(shd, hi_c, cel) * (1.0 - metalness * 0.5) + env_refl * 0.7 + spec_band * 0.85 + rig.c_rim * rim * 0.25) * rig.exposure;
    } else {
        let diff_term = diffuse_albedo * (ambient + rig.c_key * on_k * 0.78 + rig.c_fill * on_f * 0.34);
        let spec_term = (rig.c_key * spec_k * 0.88 + rig.c_fill * spec_f * 0.36) * fresnel
            + rig.c_key * coat_k * 0.78
            + env_refl * mix(0.38, 1.0, metalness + coat_weight * 0.45)
            + fuzz_energy
            + rig.c_rim * rim * 0.14;
        lit = (diff_term + spec_term) * rig.exposure;
    }

    if (selected) {
        let sel_rim = safe_pow(1.0 - ndotv, 2.2) * 0.38;
        lit += vec3<f32>(0.48, 0.42, 0.96) * sel_rim;
    }

    return finish_output(lit, alpha, encode_srgb);
}
