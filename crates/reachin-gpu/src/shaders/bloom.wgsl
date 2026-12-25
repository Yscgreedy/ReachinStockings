struct BloomUniforms {
    params: vec4<f32>, // x = inv_src_w, y = inv_src_h, z = threshold, w = knee
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> bloom: BloomUniforms;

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

fn luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn karis_weight(c: vec3<f32>) -> f32 {
    return 1.0 / (1.0 + luma(c));
}

fn soft_threshold(c: vec3<f32>, threshold: f32, knee: f32) -> vec3<f32> {
    let br = max(c.r, max(c.g, c.b));
    let k = max(knee, 0.0001);
    var rq = clamp(br - threshold + k, 0.0, 2.0 * k);
    rq = (rq * rq) / (4.0 * k);
    let weight = max(rq, br - threshold) / max(br, 0.0001);
    return max(c, vec3<f32>(0.0)) * weight;
}

fn sample_src(uv: vec2<f32>) -> vec3<f32> {
    return max(textureSampleLevel(src_tex, src_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb, vec3<f32>(0.0));
}

// 13-tap Jimenez downsample with soft-knee highlight extraction and Karis weighting
// on the 5 overlapping sub-quads to prevent bright micro-glint flickering.
@fragment
fn fs_bloom_prefilter_down(in: FsOut) -> @location(0) vec4<f32> {
    let t = bloom.params.xy;
    let uv = in.uv;
    let a = sample_src(uv + vec2<f32>(-2.0, -2.0) * t);
    let b = sample_src(uv + vec2<f32>( 0.0, -2.0) * t);
    let c = sample_src(uv + vec2<f32>( 2.0, -2.0) * t);
    let d = sample_src(uv + vec2<f32>(-1.0, -1.0) * t);
    let e = sample_src(uv + vec2<f32>( 1.0, -1.0) * t);
    let f = sample_src(uv + vec2<f32>(-2.0,  0.0) * t);
    let g = sample_src(uv);
    let h = sample_src(uv + vec2<f32>( 2.0,  0.0) * t);
    let i = sample_src(uv + vec2<f32>(-1.0,  1.0) * t);
    let j = sample_src(uv + vec2<f32>( 1.0,  1.0) * t);
    let k = sample_src(uv + vec2<f32>(-2.0,  2.0) * t);
    let l = sample_src(uv + vec2<f32>( 0.0,  2.0) * t);
    let m = sample_src(uv + vec2<f32>( 2.0,  2.0) * t);

    let g0 = (a + b + f + g) * 0.25;
    let g1 = (b + c + g + h) * 0.25;
    let g2 = (f + g + k + l) * 0.25;
    let g3 = (g + h + l + m) * 0.25;
    let g4 = (d + e + i + j) * 0.25;

    let kw0 = karis_weight(g0) * 0.125;
    let kw1 = karis_weight(g1) * 0.125;
    let kw2 = karis_weight(g2) * 0.125;
    let kw3 = karis_weight(g3) * 0.125;
    let kw4 = karis_weight(g4) * 0.500;
    let avg = (g0 * kw0 + g1 * kw1 + g2 * kw2 + g3 * kw3 + g4 * kw4)
        / max(kw0 + kw1 + kw2 + kw3 + kw4, 1e-4);

    let out_rgb = soft_threshold(avg, bloom.params.z, bloom.params.w);
    return vec4<f32>(out_rgb, 1.0);
}

// Standard 13-tap Jimenez downsample for pyramid levels 1..N.
@fragment
fn fs_bloom_down(in: FsOut) -> @location(0) vec4<f32> {
    let t = bloom.params.xy;
    let uv = in.uv;
    let a = sample_src(uv + vec2<f32>(-2.0, -2.0) * t);
    let b = sample_src(uv + vec2<f32>( 0.0, -2.0) * t);
    let c = sample_src(uv + vec2<f32>( 2.0, -2.0) * t);
    let d = sample_src(uv + vec2<f32>(-1.0, -1.0) * t);
    let e = sample_src(uv + vec2<f32>( 1.0, -1.0) * t);
    let f = sample_src(uv + vec2<f32>(-2.0,  0.0) * t);
    let g = sample_src(uv);
    let h = sample_src(uv + vec2<f32>( 2.0,  0.0) * t);
    let i = sample_src(uv + vec2<f32>(-1.0,  1.0) * t);
    let j = sample_src(uv + vec2<f32>( 1.0,  1.0) * t);
    let k = sample_src(uv + vec2<f32>(-2.0,  2.0) * t);
    let l = sample_src(uv + vec2<f32>( 0.0,  2.0) * t);
    let m = sample_src(uv + vec2<f32>( 2.0,  2.0) * t);

    let g0 = (a + b + f + g) * 0.25;
    let g1 = (b + c + g + h) * 0.25;
    let g2 = (f + g + k + l) * 0.25;
    let g3 = (g + h + l + m) * 0.25;
    let g4 = (d + e + i + j) * 0.25;
    let out_rgb = g0 * 0.125 + g1 * 0.125 + g2 * 0.125 + g3 * 0.125 + g4 * 0.500;
    return vec4<f32>(out_rgb, 1.0);
}

// 9-tap tent upsample blended additively (ONE + ONE) onto the next larger mip.
@fragment
fn fs_bloom_up(in: FsOut) -> @location(0) vec4<f32> {
    let t = bloom.params.xy * bloom.params.z;
    let uv = in.uv;
    let a = sample_src(uv + vec2<f32>(-1.0, -1.0) * t);
    let b = sample_src(uv + vec2<f32>( 0.0, -1.0) * t);
    let c = sample_src(uv + vec2<f32>( 1.0, -1.0) * t);
    let d = sample_src(uv + vec2<f32>(-1.0,  0.0) * t);
    let e = sample_src(uv);
    let f = sample_src(uv + vec2<f32>( 1.0,  0.0) * t);
    let g = sample_src(uv + vec2<f32>(-1.0,  1.0) * t);
    let h = sample_src(uv + vec2<f32>( 0.0,  1.0) * t);
    let i = sample_src(uv + vec2<f32>( 1.0,  1.0) * t);

    let out_rgb = (e * 4.0 + (b + d + f + h) * 2.0 + (a + c + g + i)) * (1.0 / 16.0);
    return vec4<f32>(out_rgb * bloom.params.w, 1.0);
}
