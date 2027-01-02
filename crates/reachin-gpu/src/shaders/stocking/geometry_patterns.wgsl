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
    out.knit = in.knit;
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

// Shared nominal cuff material response; see reachin_textile::welt.
fn lace_welt_material(base_cover: f32, denier: f32, motif: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(max(motif.x, base_cover * 0.16), max(denier, 128.0 * motif.x), motif.y * 0.40);
}

fn solid_welt_material(base_cover: f32, denier: f32, t: f32) -> vec3<f32> {
    let bevel_top = exp(-sqr((t - 0.08) / 0.09)) * 0.42;
    let bevel_bot = -exp(-sqr((t - 0.92) / 0.09)) * 0.36;
    return vec3<f32>(max(base_cover, 0.95), clamp(denier * 2.3, 120.0, 180.0), bevel_top + bevel_bot);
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

fn facet_response(id: vec2<f32>, n: vec3<f32>, fiber_t: vec3<f32>, fiber_b: vec3<f32>,
                  h: vec3<f32>, sigma: f32) -> f32 {
    let h1 = hash11(id.x * 127.1 + id.y * 311.7);
    let h2 = hash11(id.x * 269.5 + id.y * 183.3);
    let h3 = hash11(id.x * 419.2 + id.y * 371.9);
    let spark = smoothstep(0.55, 0.88, h3);
    let facet_n = normalize(n + fiber_t * (h1 - 0.5) * 1.15 + fiber_b * (h2 - 0.5) * 0.85);
    let ndoth = max(dot(facet_n, h), 0.0);
    let ang = acos(clamp(ndoth, 0.0, 1.0));
    let lobe = exp(-0.5 * sqr(ang / sigma)) * sqr(0.065 / sigma);
    return spark * lobe;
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
    stabilized: bool,
) -> f32 {
    let fade = macro_w * (1.0 - smoothstep(0.09, 0.32, footprint));
    if (fade <= 0.001) {
        return 0.0;
    }
    let h = normalize(l_dir + v_dir);
    let sigma = sqrt(0.065 * 0.065 + 0.55 * footprint * footprint);
    var response = 0.0;
    if (!stabilized) {
        response = facet_response(floor(cell * 1.5), n, fiber_t, fiber_b, h, sigma);
    } else {
        // Integrate radiance across the nearest facet boundaries. Blending
        // random normals instead would create spurious intermediate glints.
        let grid = cell * 1.5 - 0.5;
        let base = floor(grid);
        let half_width = clamp(0.75 * footprint, 0.04, 0.5);
        let w = smoothstep(vec2<f32>(0.5 - half_width), vec2<f32>(0.5 + half_width), fract(grid));
        for (var i = 0; i < 4; i++) {
            let offset = vec2<f32>(f32(i & 1), f32(i >> 1u));
            let weight = mix(1.0 - w, w, offset);
            let k = weight.x * weight.y;
            if (k > 0.0) {
                response += k * facet_response(base + offset, n, fiber_t, fiber_b, h, sigma);
            }
        }
    }
    let crispness = 1.15 - 0.55 * saturate(dpf_softness / 100.0);
    return fade * response * (0.35 + 0.65 * sheen + 0.45 * oiliness) * crispness;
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
