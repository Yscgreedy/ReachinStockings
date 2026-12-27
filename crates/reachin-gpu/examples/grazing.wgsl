// Diagnostic V1 adapter, appended to the unmodified Studio shader.
// A row is one central orthographic ray. Columns are the five plate states.
struct RayInput {
    optics_layers: vec4<f32>,
    angles: vec4<f32>,
}
@group(0) @binding(5) var<storage, read> samples100: array<RayInput>;
struct PlateVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) layer: u32,
}
@vertex fn plate_vs(@builtin(vertex_index) i:u32, @builtin(instance_index) layer:u32) -> PlateVertex {
    let p = array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
    return PlateVertex(vec4(p[i],0.,1.),layer);
}

@fragment fn plate_fs(p:PlateVertex) -> @location(0) vec4<f32> {
    let row = samples100[u32(p.pos.y)];
    let col = u32(p.pos.x);
    let v = vec3(row.angles.xy,row.angles.z);
    let l = vec3(row.angles.w,0.,sqrt(max(0.,1.-sqr(row.angles.w))));
    let is_v = col >= 5u;
    let channel = col % 5u;
    let n = vec3(0.,0.,1.);
    let t = vec3(1.,0.,0.);
    let b = vec3(0.,1.,0.);
    if p.layer == 0u {
        var bg = select(0.,1.,channel == 1u || channel == 3u);
        if channel == 4u { bg = .18 * l.z / 3.14159265; }
        return vec4(vec3(bg),1.);
    }
    if (channel != 2u && channel != 3u) || f32(p.layer)>row.optics_layers.w { discard; }
    let c = row.optics_layers.x;
    let g = row.optics_layers.y;
    let fixed = row.optics_layers.z;
    let mu = max(.09,abs(v.z));
    // With eta=1 the production slab has no interface losses. Convert the
    // normal transmittance to optical depth, already corrected for path.
    let tau = -log(max(g/max(c,1e-6),1e-30)) * pow(mu,-1.05);
    let budget = filament_budget(c,tau,1.,1.);
    var alpha = clamp(fixed+c-budget.y,0.,1.);
    if g>c || c+fixed>1.00000048 { alpha = 55./255.; }
    let f0 = sqr((1.54-1.)/(1.54+1.));
    var spec = 0.;
    // Midpoint quadrature over the same 16 cm square emitter at 2 m.
    for (var x=0; x<4; x++) {
        for (var y=0; y<4; y++) {
            let local = normalize(l + vec3(l.z,0.,-l.x)*(f32(x)-1.5)*.02 + b*(f32(y)-1.5)*.02);
            spec += eval_ggx_aniso(n,t,b,v,select(local,local.yxz,is_v),.35,.6,f0)/16.;
        }
    }
    return vec4(vec3(spec),alpha);
}
