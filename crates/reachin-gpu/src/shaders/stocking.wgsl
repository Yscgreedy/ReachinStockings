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
    // Panels carry a direct course. Leg triangles can cross multiple cuts.
    // Keep render UVs for fitted strain, trim, damage and authored patterns.
    let charted = in.knit.w > -2.0 && any(in.knit != vec4<f32>(0.0));
    let stabilized = charted && in.knit.z > 0.5;
    var course = in.knit.y;
    if (in.knit.w > 0.5) {
        course = 0.0;
        for (var i = 0u; i < 6u; i++) {
            let band = skin.knit_bands[i];
            if (band.y > band.x && in.knit.y >= band.x) {
                course = band.z + band.w * saturate((in.knit.y - band.x) / (band.y - band.x));
            }
        }
    }
    let address = vec2<f32>(in.knit.x, course);
    let knit_cell = select(in.uv * u.fabric.zw, address, charted);
    let cell_dx = select(dpdx(in.uv) * u.fabric.zw, dpdx(address), charted);
    let cell_dy = select(dpdy(in.uv) * u.fabric.zw, dpdy(address), charted);
    let knit_scale = max(u.fabric.zw, vec2<f32>(1.0));
    let knit_uv = select(in.uv, address / knit_scale, charted);
    let knit_fw = select(uv_fw, (abs(cell_dx) + abs(cell_dy)) / knit_scale, charted);
    let world_dx = dpdx(in.world_pos);
    let world_dy = dpdy(in.world_pos);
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
    let grain = yarn_grain(knit_uv, knit_fw) * u.motif_dye.w * select(1.0, mix(0.18, 1.0, macro_weight), plain);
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
    var glint_cell = knit_cell;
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
        let pitch = select(uv_fw * freq, abs(cell_dx) + abs(cell_dy), charted);
        // Cover the diagonal as the yarn rotates under a pixel. A smooth
        // norm avoids the derivative kink at equal warp/weft footprint.
        let footprint = select(max(pitch.x, pitch.y), length(pitch), stabilized);
        glint_footprint = footprint;
        if (use_filaments) { tilt = filament_tilt(knit_cell, footprint); }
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
            let slip = eval_tension_slippage(knit_uv, stretch, bias, u.motif_dye.w, macro_weight);
            let cell = knit_cell + vec2<f32>(0.32, -0.21) * grain + slip.xy;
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
            let fade = 1.0 - smoothstep(0.16, 0.58, knit_fw.x * wale);
            n_pert.x += 0.25 * sin(knit_uv.x * wale * TAU) * fade;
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
    var t_dir = normalize(in.tangent.xyz);
    var b_dir = normalize(cross(n_geo, t_dir)) * in.tangent.w;
    // Invert the screen differential of the material chart on the posed
    // surface. Preserve handedness even across mirrored panel islands.
    let det = cell_dx.x * cell_dy.y - cell_dx.y * cell_dy.x;
    if (charted && abs(det) > 1e-5 * length(cell_dx) * length(cell_dy)) {
        let hoop = (world_dx * cell_dy.y - world_dy * cell_dx.y) * sign(det);
        let axial = (world_dy * cell_dx.x - world_dx * cell_dy.x) * sign(det);
        let projected = hoop - n_geo * dot(hoop, n_geo);
        let lateral = cross(n_geo, projected);
        let orientation = dot(lateral, axial);
        if (abs(orientation) > 1e-5 * length(hoop) * length(axial)) {
            t_dir = normalize(projected);
            b_dir = normalize(lateral) * sign(orientation);
        }
    }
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
        filter_data = vec3<f32>(u.pbr_controls.yz, stitch_signal(knit_cell, cell_dx, cell_dy));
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
            macro_weight, sheen, oiliness, u.skin_color.w, stabilized,
        ) + 0.55 * eval_filament_glint(
            glint_cell, n, fiber_t, fiber_b, v_dir, rig.l_fill, glint_footprint,
            macro_weight, sheen, oiliness, u.skin_color.w, stabilized,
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

