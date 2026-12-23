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

const TAU: f32 = 6.28318530718;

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

fn linear_to_srgb_vec(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl * 12.92;
    let hi = 1.055 * pow(max(cl, vec3<f32>(0.0001)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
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

fn eval_lace(u_coord: f32, s: f32, s_end: f32, welt_h: f32) -> vec2<f32> {
    let d = s_end - s;
    if (d < 0.0 || d > welt_h) {
        return vec2<f32>(0.0, 0.0);
    }
    let t = d / max(welt_h, 0.001);
    let scallops = abs(sin(u_coord * 14.0 * TAU));
    let floral = abs(sin(u_coord * 28.0 * TAU) * cos(t * 6.0 * TAU));
    let eyelet = smoothstep(0.28, 0.48, floral);
    let edge_cut = 1.0 - smoothstep(0.82 - 0.12 * scallops, 0.96 - 0.08 * scallops, t);
    let solid_band = 1.0 - smoothstep(0.22, 0.34, t);
    let alpha = clamp(solid_band + edge_cut * (0.45 + 0.55 * eyelet), 0.0, 1.0);
    return vec2<f32>(alpha, floral * alpha);
}

fn finish_output(color: vec3<f32>, alpha: f32, encode_srgb: bool) -> vec4<f32> {
    var rgb = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    if (encode_srgb) {
        rgb = linear_to_srgb_vec(rgb);
    }
    // Premultiplied alpha as required by nsh-gpu.
    return vec4<f32>(rgb * alpha, alpha);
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

    let n_geo = normalize(in.normal);
    let v_dir = normalize(u.camera_pos.xyz - in.world_pos);
    let ndotv = max(dot(n_geo, v_dir), 0.04);

    // Three-point studio lighting.
    let l_key = normalize(vec3<f32>(0.55, 0.80, 0.72));
    let l_fill = normalize(vec3<f32>(-0.70, 0.35, 0.45));
    let l_rim = normalize(vec3<f32>(-0.15, 0.65, -0.85));

    let skin_lin = u.skin_color.rgb;

    if (!is_stocking) {
        // Reference mannequin skin shading.
        let diff_k = max(dot(n_geo, l_key), 0.0);
        let diff_f = max(dot(n_geo, l_fill), 0.0);
        let rim = pow(1.0 - ndotv, 2.8) * max(dot(n_geo, l_rim) * 0.5 + 0.5, 0.0);
        let h_k = normalize(l_key + v_dir);
        let spec = pow(max(dot(n_geo, h_k), 0.0), 26.0) * 0.14;

        var skin_col = skin_lin * (0.28 + 0.72 * diff_k + 0.24 * diff_f)
            + vec3<f32>(0.98, 0.90, 0.85) * (spec + rim * 0.18);

        // Soft ambient studio darkening near feet & floor contact.
        let ao = smoothstep(0.0, 0.14, in.world_pos.y) * 0.25 + 0.75;
        skin_col *= ao;

        // Subtle shadow tint for Anime NPR mode.
        if (style == 2u) {
            let cel = smoothstep(0.28, 0.34, diff_k);
            let lit = skin_lin * 1.04;
            let shd = skin_lin * vec3<f32>(0.84, 0.73, 0.76);
            skin_col = mix(shd, lit, cel) + vec3<f32>(0.95, 0.90, 0.92) * rim * 0.12;
        }

        return finish_output(skin_col, 1.0, encode_srgb);
    }

    // --- Stocking Debug Modes ---
    if (debug_view == 1u) {
        let t = (in.stretch - 0.95) / 1.15;
        return finish_output(heat_ramp(t), 1.0, encode_srgb);
    } else if (debug_view == 2u) {
        let gx = abs(fract(in.uv.x * 16.0) - 0.5);
        let gy = abs(fract(in.uv.y * 24.0) - 0.5);
        let line = 1.0 - smoothstep(0.025, 0.06, min(gx, gy));
        let checker = (floor(in.uv.x * 16.0) + floor(in.uv.y * 24.0)) % 2.0;
        var c = mix(vec3<f32>(0.18, 0.22, 0.28), vec3<f32>(0.34, 0.38, 0.46), checker);
        c = mix(c, vec3<f32>(0.95, 0.72, 0.25), line * 0.85);
        return finish_output(c, 1.0, encode_srgb);
    } else if (debug_view == 3u) {
        let wx = abs(fract(in.uv.x * 20.0) - 0.5);
        let wy = abs(fract(in.uv.y * 32.0) - 0.5);
        let edge = 1.0 - smoothstep(0.04, 0.09, min(wx, wy));
        if (edge < 0.15) {
            discard;
        }
        return finish_output(vec3<f32>(0.38, 0.88, 0.98), edge * 0.92, encode_srgb);
    }

    // --- Procedural Micro-Weave ---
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
    var yarn = u.base_color.rgb;
    var n_pert = vec2<f32>(0.0, 0.0);
    var weave_alpha = 1.0;

    if (weave_type == 0u) {
        // Plain sheer nylon interlock.
        let fx = sin(in.uv.x * micro_scale * TAU);
        let fy = cos(in.uv.y * micro_scale * 1.35 * TAU);
        n_pert = vec2<f32>(cos(in.uv.x * micro_scale * TAU) * 0.08, -sin(in.uv.y * micro_scale * 1.35 * TAU) * 0.06);
        weave_alpha = 0.94 + 0.06 * fx * fy;
    } else if (weave_type == 1u) {
        // Vertical micro-rib.
        let ph = in.uv.x * micro_scale * 0.85 * TAU;
        n_pert = vec2<f32>(cos(ph) * 0.30, 0.0);
        let rib = sin(ph) * 0.5 + 0.5;
        denier *= (0.78 + 0.44 * rib);
        weave_alpha = 0.88 + 0.12 * rib;
    } else if (weave_type == 2u) {
        // Stretch-warped diamond fishnet.
        let sx = micro_scale * 0.55 / clamp(stretch, 1.0, 2.2);
        let sy = micro_scale * 0.78;
        let d1 = abs(fract(in.uv.x * sx + in.uv.y * sy) - 0.5);
        let d2 = abs(fract(in.uv.x * sx - in.uv.y * sy) - 0.5);
        let rope = 1.0 - smoothstep(0.05, 0.105, min(d1, d2));
        n_pert = vec2<f32>(select(-0.35, 0.35, d1 < d2) * rope, 0.28 * rope);
        weave_alpha = rope;
        denier = max(denier, 120.0 * rope);
    } else {
        // Opaque matte velvet.
        let fx = sin(in.uv.x * micro_scale * 1.4 * TAU);
        let fy = sin(in.uv.y * micro_scale * 1.4 * TAU);
        n_pert = vec2<f32>(fx * 0.10, fy * 0.10);
        weave_alpha = 0.99;
    }

    // Structural reinforcement zones.
    if (reinf_toe && in.s_param < 0.085) {
        denier = max(denier * 2.1, 85.0);
        weave_alpha = max(weave_alpha, 0.90);
    }
    if (reinf_heel && in.s_param > 0.095 && in.s_param < 0.165 && abs(in.uv.x - 0.5) < 0.19) {
        denier = max(denier * 1.9, 80.0);
        weave_alpha = max(weave_alpha, 0.88);
    }
    if (reinf_gusset && in.s_param > 0.90 && abs(in.uv.x - 0.5) < 0.14) {
        denier = max(denier * 1.7, 75.0);
        weave_alpha = max(weave_alpha, 0.86);
    }

    // Back seam (u = 0.5).
    if (back_seam) {
        let ds = abs(in.uv.x - 0.5);
        let seam = 1.0 - smoothstep(0.003, 0.0085, ds);
        denier += 110.0 * seam;
        weave_alpha = max(weave_alpha, 0.98 * seam);
        n_pert.x += select(0.45, -0.45, in.uv.x < 0.5) * seam;
    }

    // Top welt & scalloped lace cuff.
    if (has_welt && in.s_param > (s_end - welt_h) && in.s_param <= s_end + 0.002) {
        if (lace_welt) {
            let l = eval_lace(in.uv.x, in.s_param, s_end, welt_h);
            weave_alpha = max(l.x, weave_alpha * 0.25);
            denier = max(denier, 125.0 * l.x);
            n_pert.y += l.y * 0.35;
        } else {
            denier = max(denier * 2.3, 120.0);
            weave_alpha = max(weave_alpha, 0.95);
        }
    }

    if (weave_type == 2u && weave_alpha < 0.05) {
        discard;
    }

    // Perturbed world-space normal via tangent frame.
    let t_dir = normalize(in.tangent.xyz);
    let b_dir = normalize(cross(n_geo, t_dir)) * in.tangent.w;
    let n = normalize(n_geo + t_dir * n_pert.x * 0.32 + b_dir * n_pert.y * 0.32);

    // Physical Denier + Stretch + Fresnel Transmittance.
    let k = 0.021;
    let beta = 0.88;
    let eff_thick = (k * denier) / (pow(stretch, stretch_power) * pow(ndotv, beta));
    var transmittance = exp(-eff_thick);

    if (weave_type == 2u) {
        transmittance = 1.0 - weave_alpha;
    }

    // Style compilation of transmittance & lighting.
    let diff_k = max(dot(n, l_key), 0.0);
    let diff_f = max(dot(n, l_fill), 0.0);
    let h_k = normalize(l_key + v_dir);
    let ndoth = max(dot(n, h_k), 0.0);
    let rim = pow(1.0 - ndotv, 2.6) * max(dot(n, l_rim) * 0.5 + 0.5, 0.15);

    var opacity = clamp((1.0 - transmittance) * weave_alpha, 0.0, 0.99);
    var lit_yarn = vec3<f32>(0.0);

    if (style == 0u) {
        // Photoreal PBR: dual-lobe anisotropic nylon specular + oil-shine clearcoat + sheen rim.
        let aniso_spec_exp = mix(24.0, 140.0, oiliness);
        let t_dot_h = dot(t_dir, h_k);
        let aniso_lobe = pow(clamp(sqrt(max(1.0 - t_dot_h * t_dot_h, 0.0)), 0.0, 1.0), 18.0 + oiliness * 55.0);
        let spec_gloss = pow(ndoth, aniso_spec_exp) * (0.14 + 0.88 * oiliness);
        let aniso_hi = aniso_lobe * ndoth * (0.08 + 0.34 * oiliness);
        let fuzz = pow(1.0 - ndotv, 3.2) * sheen * 0.36;

        lit_yarn = yarn * (0.28 + 0.72 * diff_k + 0.25 * diff_f)
            + vec3<f32>(0.98, 0.95, 0.94) * (spec_gloss + aniso_hi + rim * rim_strength * 0.22)
            + mix(yarn, vec3<f32>(0.85, 0.82, 0.86), 0.45) * fuzz;
    } else if (style == 1u) {
        // Stylized PBR: sculpted clean highlight & boosted silhouette contrast.
        let band = smoothstep(1.0 - hi_width * 0.65, 1.0 - hi_width * 0.2, ndoth);
        let soft_spec = pow(ndoth, mix(18.0, 64.0, oiliness)) * (0.22 + 0.55 * oiliness);
        opacity = clamp(smoothstep(0.06, 0.94, opacity), 0.0, 0.99);
        lit_yarn = yarn * (0.34 + 0.66 * diff_k + 0.28 * diff_f)
            + vec3<f32>(0.96, 0.94, 0.98) * (band * 0.18 + soft_spec + rim * rim_strength * 0.35);
    } else {
        // Anime NPR: stepped Fresnel Denier ramp + crisp leg specular strip.
        let q_steps = max(npr_steps, 2.0);
        let q_op = floor(opacity * q_steps + 0.35) / q_steps;
        opacity = clamp(mix(opacity, q_op, 0.72) * weave_alpha, 0.0, 0.99);

        let cel = smoothstep(0.24, 0.30, diff_k);
        let shd_col = yarn * vec3<f32>(0.76, 0.72, 0.88);
        let lit_col = yarn * 1.18 + vec3<f32>(0.025, 0.022, 0.032);
        let strip = smoothstep(1.0 - hi_width * 0.38, 1.0 - hi_width * 0.26, abs(dot(b_dir, l_key) * 0.35 + ndoth));
        let crisp_hi = smoothstep(0.86 - hi_width * 0.25, 0.89 - hi_width * 0.25, ndoth);

        lit_yarn = mix(shd_col, lit_col, cel)
            + vec3<f32>(0.95, 0.93, 1.0) * (max(crisp_hi, strip * 0.25) * (0.26 + 0.45 * oiliness) + rim * rim_strength * 0.42);
    }

    // Output yarn layered over skin via premultiplied alpha blending.
    return finish_output(lit_yarn, opacity, encode_srgb);
}
