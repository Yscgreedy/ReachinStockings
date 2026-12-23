struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    base_color: vec4<f32>,    // rgb = yarn color, w = denier
    skin_color: vec4<f32>,    // rgb = skin color, w = micro_scale
    params_a: vec4<f32>,      // x = sheen, y = oiliness, z = stretch_power, w = s_end
    params_b: vec4<f32>,      // x = welt_height, y = npr_steps, z = highlight_width, w = rim_strength
    flags: vec4<u32>,         // x = weave_type, y = style_profile, z = debug_view, w = pass_flags
    // pass_flags bitmask: 1=is_stocking, 2=has_welt, 4=lace_welt, 8=back_seam, 16=reinf_toe, 32=reinf_heel, 64=reinf_gusset, 128=srgb_encode
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) stretch: f32,
    @location(5) s_param: f32,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) stretch: f32,
    @location(5) s_param: f32,
};

struct BackdropOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) screen_uv: vec2<f32>,
};

struct FloorOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

const TAU: f32 = 6.28318530718;

fn linear_to_srgb_vec(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl * 12.92;
    let hi = 1.055 * pow(max(cl, vec3<f32>(0.0001)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
}

fn srgb_to_linear_vec(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl / 12.92;
    let hi = pow(max((cl + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0001)), vec3<f32>(2.4));
    return select(hi, lo, cl <= vec3<f32>(0.04045));
}

fn finish_output(color: vec3<f32>, alpha: f32, encode_srgb: bool) -> vec4<f32> {
    var rgb = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    if (encode_srgb) {
        rgb = linear_to_srgb_vec(rgb);
    }
    // Premultiplied alpha as required by nsh-gpu.
    return vec4<f32>(rgb * alpha, alpha);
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
    let style = u.flags.y;
    let uv = in.screen_uv;

    // Subtle vertical cyclorama sweep with a soft studio halo behind the mannequin.
    let horizon = smoothstep(0.05, 0.42, uv.y) * (1.0 - smoothstep(0.45, 0.98, uv.y));
    let top_fade = smoothstep(0.42, 1.0, uv.y);
    let center_d = length((uv - vec2<f32>(0.5, 0.42)) * vec2<f32>(1.05, 1.35));
    let halo = exp(-center_d * center_d * 2.6);
    let vignette = 1.0 - smoothstep(0.55, 1.25, length((uv - vec2<f32>(0.5, 0.48)) * vec2<f32>(1.15, 1.0)));

    var low_col = vec3<f32>(0.013, 0.015, 0.020);
    var mid_col = vec3<f32>(0.028, 0.032, 0.044);
    var top_col = vec3<f32>(0.009, 0.011, 0.017);

    if (style == 2u) {
        // Slightly cooler, cleaner studio blue-violet tint for Anime NPR.
        low_col = vec3<f32>(0.018, 0.020, 0.030);
        mid_col = vec3<f32>(0.038, 0.042, 0.062);
        top_col = vec3<f32>(0.014, 0.016, 0.026);
    }

    var bg = mix(low_col, mid_col, horizon);
    bg = mix(bg, top_col, top_fade * 0.85);
    bg += vec3<f32>(0.022, 0.025, 0.032) * halo;
    bg *= (0.72 + 0.28 * vignette);

    return finish_output(bg, 1.0, encode_srgb);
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
    let p = in.world_pos.xz;
    let fw = fwidth(p);

    let r = length(p);
    let above_floor = smoothstep(0.0, 0.08, u.camera_pos.y);
    let radial_alpha = (1.0 - smoothstep(0.55, 3.6, r)) * above_floor;
    if (radial_alpha < 0.002) {
        discard;
    }

    // Soft studio pool light under the standing figure.
    let pool = exp(-dot(p - vec2<f32>(0.0, 0.06), p - vec2<f32>(0.0, 0.06)) * 1.45);
    var col = mix(vec3<f32>(0.014, 0.016, 0.022), vec3<f32>(0.050, 0.054, 0.066), pool);

    // Subtle anti-aliased studio reference rings & grid lines.
    let grid_scale = 2.0; // 0.5m major grid
    let g_uv = abs(fract(p * grid_scale - 0.5) - 0.5) / max(fw * grid_scale, vec2<f32>(0.0005));
    let g_line = 1.0 - min(min(g_uv.x, g_uv.y), 1.0);
    let ring_d = abs(fract(r * 2.0 - 0.5) - 0.5) / max(length(fw) * 2.0, 0.0005);
    let ring_line = 1.0 - min(ring_d, 1.0);
    let grid_fade = (1.0 - smoothstep(0.6, 2.6, r)) * 0.11;
    col += vec3<f32>(0.06, 0.07, 0.09) * max(g_line * 0.7, ring_line * 0.55) * grid_fade;

    // Dual-foot soft contact shadow (mannequin feet sit at x ≈ ±0.092, z ∈ [-0.03, 0.21]).
    let foot_l = (p - vec2<f32>(-0.092, 0.088)) / vec2<f32>(0.055, 0.135);
    let foot_r = (p - vec2<f32>(0.092, 0.088)) / vec2<f32>(0.055, 0.135);
    let contact_l = exp(-dot(foot_l, foot_l) * 1.9);
    let contact_r = exp(-dot(foot_r, foot_r) * 1.9);

    // Tight sole occlusion core directly under each foot.
    let sole_l = (p - vec2<f32>(-0.092, 0.092)) / vec2<f32>(0.038, 0.105);
    let sole_r = (p - vec2<f32>(0.092, 0.092)) / vec2<f32>(0.038, 0.105);
    let ao_core = max(exp(-dot(sole_l, sole_l) * 2.6), exp(-dot(sole_r, sole_r) * 2.6));

    // Broad soft directional shadow cast opposite key light (0.55, 0.80, 0.72).
    let cast_p = (p - vec2<f32>(-0.11, -0.09)) / vec2<f32>(0.26, 0.24);
    let cast_shd = exp(-dot(cast_p, cast_p) * 1.45);

    let shadow_factor = clamp(
        1.0 - (ao_core * 0.62 + max(contact_l, contact_r) * 0.32 + cast_shd * 0.22),
        0.18,
        1.0,
    );
    col *= shadow_factor;

    return finish_output(col, radial_alpha * 0.94, encode_srgb);
}

// ============================================================================
// Mannequin & Stocking Surface Shader
// ============================================================================

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_pos = u.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = normalize(in.normal);
    out.tangent = in.tangent;
    out.uv = in.uv;
    out.stretch = in.stretch;
    out.s_param = in.s_param;
    return out;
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

// Anti-aliased line factor given distance to nearest cell center [0..0.5], line half-width, and derivative.
fn aa_stripe(dist_to_edge: f32, half_width: f32, fw: f32) -> f32 {
    let w = max(fw * 0.85, 0.004);
    return 1.0 - smoothstep(half_width - w, half_width + w, dist_to_edge);
}

// Richer multi-motif scalloped lace welt + subtle silicone stay-up band sheen.
// Returns vec3(alpha, relief_bump, silicone_sheen).
fn eval_lace(u_coord: f32, s: f32, s_end: f32, welt_h: f32, uv_fw: vec2<f32>) -> vec3<f32> {
    let d = s_end - s;
    if (d < 0.0 || d > welt_h) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let t = d / max(welt_h, 0.001);
    let fw_u = uv_fw.x;
    let fw_t = uv_fw.y / max(welt_h, 0.001);

    // Scalloped lower wave + delicate picot edge beading.
    let scallop_phase = u_coord * 14.0 * TAU;
    let scallops = abs(sin(scallop_phase));
    let scallop_edge = 0.84 - 0.13 * scallops;
    let edge_aa = max(fw_t * 1.1, 0.015);
    let edge_cut = 1.0 - smoothstep(scallop_edge - edge_aa, scallop_edge + edge_aa, t);

    let picot = smoothstep(0.65, 0.92, abs(sin(u_coord * 56.0 * TAU)))
        * (1.0 - smoothstep(0.015, 0.055, abs(t - scallop_edge)));

    // Fine diagonal tulle mesh filling the lace band.
    let tulle_f = 34.0;
    let t1 = abs(fract(u_coord * tulle_f + t * 5.2) - 0.5);
    let t2 = abs(fract(u_coord * tulle_f - t * 5.2) - 0.5);
    let tulle_aa = clamp(max(fw_u * tulle_f, fw_t * 5.2), 0.02, 0.22);
    let tulle = (1.0 - smoothstep(0.045, 0.045 + tulle_aa, min(t1, t2))) * 0.62;

    // Dual floral / rosette medallions nested inside each scallop.
    let cell_u = fract(u_coord * 14.0) - 0.5;
    let cell_t = (t - 0.50) * 1.15;
    let r_med = length(vec2<f32>(cell_u, cell_t));
    let ang = atan2(cell_t, cell_u);
    let petals = 0.5 + 0.5 * cos(ang * 6.0);
    let outer_ring = 1.0 - smoothstep(0.05, 0.11, abs(r_med - (0.20 + 0.045 * petals)));
    let center_bud = 1.0 - smoothstep(0.045, 0.095, r_med);
    let secondary = 1.0 - smoothstep(0.04, 0.085, length(vec2<f32>(abs(cell_u) - 0.36, (t - 0.64) * 1.3)));
    let floral = clamp(outer_ring * 0.85 + center_bud + secondary * 0.72, 0.0, 1.0);

    // Elastic top solid cuff + subtle satin silicone grip sheen strip.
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

    // Compute screen-space UV derivatives unconditionally in uniform control flow.
    let uv_fw = fwidth(in.uv);

    let n_geo = normalize(in.normal);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let ndotv = max(dot(n_geo, v_dir), 0.04);

    // Three-point studio lighting.
    let l_key = normalize(vec3<f32>(0.55, 0.80, 0.72));
    let l_fill = normalize(vec3<f32>(-0.70, 0.35, 0.45));
    let l_rim = normalize(vec3<f32>(-0.15, 0.65, -0.85));

    // Convert artist-facing sRGB skin swatch values into linear lighting space.
    let skin_lin = srgb_to_linear_vec(u.skin_color.rgb);

    if (!is_stocking) {
        // Reference mannequin skin shading with subtle subsurface warmth.
        let diff_k = max(dot(n_geo, l_key), 0.0);
        let diff_f = max(dot(n_geo, l_fill), 0.0);
        let wrap_k = clamp((dot(n_geo, l_key) + 0.32) / 1.32, 0.0, 1.0);
        let sss_band = max(wrap_k - diff_k, 0.0);
        let rim = pow(1.0 - ndotv, 2.8) * max(dot(n_geo, l_rim) * 0.5 + 0.5, 0.0);
        let h_k = normalize(l_key + v_dir);
        let spec = pow(max(dot(n_geo, h_k), 0.0), 28.0) * 0.14;

        var skin_col = skin_lin * (0.27 + 0.70 * diff_k + 0.24 * diff_f)
            + vec3<f32>(0.92, 0.42, 0.28) * skin_lin * sss_band * 0.22
            + vec3<f32>(0.98, 0.90, 0.85) * (spec + rim * 0.18);

        // Soft ambient studio darkening near feet & floor contact.
        let ao = smoothstep(0.0, 0.15, in.world_pos.y) * 0.26 + 0.74;
        skin_col *= ao;

        // Subtle shadow tint for Anime NPR mode.
        if (style == 2u) {
            let cel = smoothstep(0.27, 0.33, diff_k);
            let lit = skin_lin * 1.04;
            let shd = skin_lin * vec3<f32>(0.83, 0.72, 0.78);
            skin_col = mix(shd, lit, cel) + vec3<f32>(0.95, 0.90, 0.94) * rim * 0.14;
        }

        return finish_output(skin_col, 1.0, encode_srgb);
    }

    // --- Stocking Debug Modes ---
    if (debug_view == 1u) {
        let t = (in.stretch - 0.95) / 1.15;
        return finish_output(heat_ramp(t), 1.0, encode_srgb);
    } else if (debug_view == 2u) {
        let g_uv = in.uv * vec2<f32>(16.0, 24.0);
        let g_fw = uv_fw * vec2<f32>(16.0, 24.0);
        let gx = abs(fract(g_uv.x) - 0.5);
        let gy = abs(fract(g_uv.y) - 0.5);
        let lx = aa_stripe(gx, 0.035, g_fw.x);
        let ly = aa_stripe(gy, 0.035, g_fw.y);
        let line = max(lx, ly);
        let checker = (floor(g_uv.x) + floor(g_uv.y)) % 2.0;
        var c = mix(vec3<f32>(0.17, 0.21, 0.27), vec3<f32>(0.33, 0.37, 0.45), checker);
        c = mix(c, vec3<f32>(0.96, 0.74, 0.26), line * 0.88);
        return finish_output(c, 1.0, encode_srgb);
    } else if (debug_view == 3u) {
        // Shaded clay surface with crisp anti-aliased quad wireframe (no harsh discard holes).
        let diff_k = max(dot(n_geo, l_key), 0.0);
        let diff_f = max(dot(n_geo, l_fill), 0.0);
        let rim = pow(1.0 - ndotv, 2.5) * 0.16;
        let clay = vec3<f32>(0.24, 0.26, 0.30) * (0.35 + 0.65 * diff_k + 0.22 * diff_f)
            + vec3<f32>(0.65, 0.72, 0.82) * rim;

        let major_scale = vec2<f32>(20.0, 32.0);
        let g_uv = in.uv * major_scale;
        let g_fw = uv_fw * major_scale;
        let dx = abs(fract(g_uv.x) - 0.5);
        let dy = abs(fract(g_uv.y) - 0.5);
        let major_line = max(
            aa_stripe(dx, 0.032, g_fw.x),
            aa_stripe(dy, 0.032, g_fw.y),
        );

        let sub_uv = g_uv * 2.0;
        let sub_fw = g_fw * 2.0;
        let sdx = abs(fract(sub_uv.x) - 0.5);
        let sdy = abs(fract(sub_uv.y) - 0.5);
        let minor_line = max(
            aa_stripe(sdx, 0.025, sub_fw.x),
            aa_stripe(sdy, 0.025, sub_fw.y),
        ) * 0.28;

        let wire_col = mix(clay, vec3<f32>(0.42, 0.88, 0.98), clamp(major_line * 0.92 + minor_line, 0.0, 1.0));
        return finish_output(wire_col, 1.0, encode_srgb);
    }

    // --- Procedural Micro-Weave with fwidth Anti-Aliasing ---
    let weave_type = u.flags.x;
    let micro_scale = u.skin_color.w;
    let stretch = max(in.stretch, 0.95);
    let sheen = u.params_a.x;
    let oiliness = u.params_a.y;
    let stretch_power = u.params_a.z;
    let s_end = u.params_a.w;
    let welt_h = u.params_b.x;
    let npr_steps = u.params_b.y;
    let hi_width = u.params_b.z;
    let rim_strength = u.params_b.w;

    var denier = u.base_color.w;
    var yarn = srgb_to_linear_vec(u.base_color.rgb);
    var n_pert = vec2<f32>(0.0, 0.0);
    var weave_alpha = 1.0;
    var knot_highlight = 0.0;
    var silicone_band = 0.0;
    var in_solid_region = false;

    if (weave_type == 0u) {
        // Plain sheer nylon interlock with frequency-based moiré suppression.
        let fx_rate = uv_fw.x * micro_scale;
        let fy_rate = uv_fw.y * micro_scale * 1.35;
        let aa_fade = 1.0 - smoothstep(0.18, 0.62, max(fx_rate, fy_rate));

        let fx = sin(in.uv.x * micro_scale * TAU);
        let fy = cos(in.uv.y * micro_scale * 1.35 * TAU);
        n_pert = vec2<f32>(
            cos(in.uv.x * micro_scale * TAU) * 0.085,
            -sin(in.uv.y * micro_scale * 1.35 * TAU) * 0.065,
        ) * aa_fade;
        weave_alpha = mix(0.96, 0.94 + 0.06 * fx * fy, aa_fade);
    } else if (weave_type == 1u) {
        // Vertical micro-rib with derivative-damped rib relief to prevent shimmering.
        let freq = micro_scale * 0.85;
        let rib_rate = uv_fw.x * freq;
        let aa_fade = 1.0 - smoothstep(0.16, 0.58, rib_rate);

        let ph = in.uv.x * freq * TAU;
        n_pert = vec2<f32>(cos(ph) * 0.32 * aa_fade, 0.0);
        let rib = sin(ph) * 0.5 + 0.5;
        denier *= mix(1.0, 0.78 + 0.44 * rib, aa_fade);
        weave_alpha = mix(0.94, 0.88 + 0.12 * rib, aa_fade);
    } else if (weave_type == 2u) {
        // Stretch-driven diamond fishnet (λ warps aspect ratio realistically) with AA edges & knots.
        let lambda = clamp(stretch, 1.0, 2.2);
        let sx = micro_scale * 0.55 / pow(lambda, 0.72);
        let sy = micro_scale * 0.78 * pow(lambda, 0.22);

        let c1 = in.uv.x * sx + in.uv.y * sy;
        let c2 = in.uv.x * sx - in.uv.y * sy;
        let d1 = abs(fract(c1) - 0.5);
        let d2 = abs(fract(c2) - 0.5);
        let f_diag = uv_fw.x * sx + uv_fw.y * sy;

        let rope_half = 0.068;
        let aa = max(f_diag * 0.75, 0.012);
        let r1 = 1.0 - smoothstep(rope_half - aa, rope_half + aa, d1);
        let r2 = 1.0 - smoothstep(rope_half - aa, rope_half + aa, d2);
        let rope = max(r1, r2);

        // Raised diamond knot intersections where both diagonal cords cross.
        let knot_dist = length(vec2<f32>(d1, d2));
        let knot_aa = max(f_diag * 0.75, 0.016);
        let knot = 1.0 - smoothstep(0.085 - knot_aa, 0.135 + knot_aa, knot_dist);
        let combined = clamp(max(rope, knot), 0.0, 1.0);

        // Smooth blend toward average net coverage at far distances to prevent moiré dropouts.
        let far_fade = smoothstep(0.24, 0.78, f_diag);
        let avg_density = clamp(rope_half * 4.4, 0.22, 0.42);
        weave_alpha = mix(combined, avg_density, far_fade);

        let strand_slope = select(-0.34, 0.34, d1 < d2);
        let knot_bump = vec2<f32>(
            select(0.24, -0.24, fract(c1) < 0.5) * knot,
            select(0.24, -0.24, fract(c2) < 0.5) * knot,
        );
        n_pert = (vec2<f32>(strand_slope * rope, 0.26 * rope) + knot_bump) * (1.0 - far_fade);
        knot_highlight = knot * (1.0 - far_fade);
        denier = max(denier, 128.0 * weave_alpha + 45.0 * knot_highlight);
    } else {
        // Opaque matte velvet with moiré suppression.
        let f_rate = max(uv_fw.x, uv_fw.y) * micro_scale * 1.4;
        let aa_fade = 1.0 - smoothstep(0.20, 0.65, f_rate);
        let fx = sin(in.uv.x * micro_scale * 1.4 * TAU);
        let fy = sin(in.uv.y * micro_scale * 1.4 * TAU);
        n_pert = vec2<f32>(fx * 0.10, fy * 0.10) * aa_fade;
        weave_alpha = 0.99;
    }

    // Structural reinforcement zones.
    if (reinf_toe && in.s_param < 0.085) {
        denier = max(denier * 2.1, 85.0);
        weave_alpha = max(weave_alpha, 0.90);
        in_solid_region = true;
    }
    if (reinf_heel && in.s_param > 0.095 && in.s_param < 0.165 && abs(in.uv.x - 0.5) < 0.19) {
        denier = max(denier * 1.9, 80.0);
        weave_alpha = max(weave_alpha, 0.88);
        in_solid_region = true;
    }
    if (reinf_gusset && in.s_param > 0.90 && abs(in.uv.x - 0.5) < 0.14) {
        denier = max(denier * 1.7, 75.0);
        weave_alpha = max(weave_alpha, 0.86);
        in_solid_region = true;
    }

    // Back seam (u = 0.5) with anti-aliased edge.
    if (back_seam) {
        let ds = abs(in.uv.x - 0.5);
        let seam_aa = max(uv_fw.x * 0.9, 0.0022);
        let seam = 1.0 - smoothstep(0.0045 - seam_aa, 0.0055 + seam_aa, ds);
        denier += 110.0 * seam;
        weave_alpha = max(weave_alpha, 0.98 * seam);
        n_pert.x += select(0.45, -0.45, in.uv.x < 0.5) * seam;
        if (seam > 0.05) {
            in_solid_region = true;
        }
    }

    // Top welt & multi-motif scalloped lace cuff with subtle silicone band sheen.
    if (has_welt && in.s_param > (s_end - welt_h) && in.s_param <= s_end + 0.002) {
        if (lace_welt) {
            let l = eval_lace(in.uv.x, in.s_param, s_end, welt_h, uv_fw);
            weave_alpha = max(l.x, weave_alpha * 0.18);
            denier = max(denier, 128.0 * l.x);
            n_pert.y += l.y * 0.38;
            silicone_band = l.z;
            if (l.x > 0.05) {
                in_solid_region = true;
            }
        } else {
            denier = max(denier * 2.3, 120.0);
            weave_alpha = max(weave_alpha, 0.95);
            in_solid_region = true;
        }
    }

    if (weave_type == 2u && !in_solid_region && weave_alpha < 0.02) {
        discard;
    }

    // Perturbed world-space normal via tangent frame.
    // Note: t_dir runs circumferentially around the leg (u); b_dir runs vertically along the leg (s).
    let t_dir = normalize(in.tangent.xyz);
    let b_dir = normalize(cross(n_geo, t_dir)) * in.tangent.w;
    let n = normalize(n_geo + t_dir * n_pert.x * 0.32 + b_dir * n_pert.y * 0.32);

    // Physical Denier + Stretch + Fresnel Transmittance.
    let k = 0.036;
    let beta = 1.05;
    let eff_thick = (k * denier) / (pow(stretch, stretch_power) * pow(ndotv, beta));
    var transmittance = exp(-eff_thick);

    if (weave_type == 2u && !in_solid_region) {
        transmittance = 1.0 - weave_alpha;
    }

    // Style compilation of transmittance & lighting.
    let diff_k = max(dot(n, l_key), 0.0);
    let diff_f = max(dot(n, l_fill), 0.0);
    let wrap_k = clamp((dot(n, l_key) + 0.35) / 1.35, 0.0, 1.0);
    let sss_term = max(wrap_k - diff_k, 0.0);
    let h_k = normalize(l_key + v_dir);
    let ndoth = max(dot(n, h_k), 0.0);
    let rim = pow(1.0 - ndotv, 2.6) * max(dot(n, l_rim) * 0.5 + 0.5, 0.15);

    var opacity = clamp((1.0 - transmittance) * weave_alpha, 0.0, 0.99);
    var lit_yarn = vec3<f32>(0.0);

    if (style == 0u) {
        // Photoreal PBR: vertical-tangent Kajiya-Kay dual-lobe anisotropic nylon specular
        // + oil-shine clearcoat + subtle skin subsurface warmth bleed-through.
        let t_primary = normalize(b_dir + n * 0.06);
        let t_secondary = normalize(b_dir - n * 0.10);
        let td1 = dot(t_primary, h_k);
        let td2 = dot(t_secondary, h_k);
        let sin_th1 = sqrt(max(1.0 - td1 * td1, 0.0));
        let sin_th2 = sqrt(max(1.0 - td2 * td2, 0.0));
        let lobe1 = pow(sin_th1, mix(26.0, 88.0, oiliness)) * ndoth;
        let lobe2 = pow(sin_th2, mix(10.0, 28.0, oiliness)) * ndoth;

        let spec_gloss = pow(ndoth, mix(28.0, 150.0, oiliness)) * (0.14 + 0.82 * oiliness);
        let aniso_spec = lobe1 * (0.18 + 0.42 * oiliness) + lobe2 * (0.08 + 0.18 * sheen);
        let fuzz = pow(1.0 - ndotv, 3.2) * sheen * 0.36;

        // Subtle warm skin subsurface scatter bleeding through sheer nylon at the terminator.
        let sss_bleed = skin_lin * vec3<f32>(1.08, 0.52, 0.36) * sss_term * transmittance * 0.34;
        // Crisp satin catchlight along raised lace silicone band & fishnet knots.
        let extra_spec = pow(ndoth, 42.0) * (silicone_band * 0.42 + knot_highlight * 0.30);

        lit_yarn = yarn * (0.28 + 0.72 * diff_k + 0.25 * diff_f)
            + sss_bleed
            + vec3<f32>(0.98, 0.95, 0.94) * (spec_gloss + aniso_spec * 0.65 + extra_spec + rim * rim_strength * 0.22)
            + mix(yarn, vec3<f32>(0.92, 0.86, 0.88), 0.5) * (lobe2 * 0.16 + fuzz);
    } else if (style == 1u) {
        // Stylized PBR: sculpted clean vertical highlight & boosted silhouette contrast.
        let band = smoothstep(1.0 - hi_width * 0.65, 1.0 - hi_width * 0.2, ndoth);
        let bh_s = dot(b_dir, h_k);
        let v_sin = sqrt(max(1.0 - bh_s * bh_s, 0.0));
        let v_ribbon = pow(v_sin, 22.0) * ndoth * 0.22;
        let soft_spec = pow(ndoth, mix(18.0, 64.0, oiliness)) * (0.20 + 0.52 * oiliness);
        let extra_spec = pow(ndoth, 32.0) * (silicone_band * 0.34 + knot_highlight * 0.22);
        opacity = clamp(smoothstep(0.06, 0.94, opacity), 0.0, 0.99);
        lit_yarn = yarn * (0.34 + 0.66 * diff_k + 0.28 * diff_f)
            + vec3<f32>(0.96, 0.94, 0.98) * (band * 0.18 + v_ribbon + soft_spec + extra_spec + rim * rim_strength * 0.35);
    } else {
        // Anime NPR: cleaner stepped Fresnel sheer ramp, crisp vertical leg specular ribbon,
        // and soft cool-lavender shadow hue shift.
        let q_steps = max(npr_steps, 2.0);
        let scaled = opacity * q_steps;
        let step_base = floor(scaled);
        let step_frac = smoothstep(0.38, 0.62, fract(scaled));
        let q_op = clamp((step_base + step_frac) / q_steps, 0.0, 1.0);
        opacity = clamp(mix(opacity, q_op, 0.78) * weave_alpha, 0.0, 0.99);

        let cel = smoothstep(0.24, 0.30, diff_k);
        let shd_col = yarn * vec3<f32>(0.72, 0.68, 0.88) + vec3<f32>(0.015, 0.012, 0.032);
        let lit_col = yarn * 1.18 + vec3<f32>(0.028, 0.024, 0.036);

        // Vertical specular ribbon running smoothly along the front ridge of the leg.
        let bh_n = dot(b_dir, h_k);
        let v_align = sqrt(max(1.0 - bh_n * bh_n, 0.0));
        let ridge = v_align * max(dot(n, v_dir), 0.0);
        let ribbon = smoothstep(0.84 - hi_width * 0.28, 0.87 - hi_width * 0.28, ridge);
        let crisp_hi = smoothstep(0.88 - hi_width * 0.22, 0.905 - hi_width * 0.22, ndoth);
        let ribbon_mask = max(ribbon * 0.82, crisp_hi);

        let rim_col = vec3<f32>(0.90, 0.88, 1.0) * rim * rim_strength * 0.44;
        lit_yarn = mix(shd_col, lit_col, cel)
            + vec3<f32>(0.97, 0.95, 1.0) * (ribbon_mask * (0.28 + 0.42 * oiliness) + silicone_band * 0.16)
            + rim_col;
    }

    // Output yarn layered over skin via premultiplied alpha blending.
    return finish_output(lit_yarn, opacity, encode_srgb);
}
