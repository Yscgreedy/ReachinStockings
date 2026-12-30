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

