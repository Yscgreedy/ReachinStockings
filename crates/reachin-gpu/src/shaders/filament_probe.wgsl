// Synthetic flat coupon. The swept direction lies in the XZ plane.
@group(0) @binding(4) var<storage, read_write> samples: array<vec4<f32>>;
@group(0) @binding(5) var<storage,read> measured_rays: array<vec4<f32>>;
fn direction(deg: f32) -> vec3<f32> {
    return vec3<f32>(sin(radians(deg)), 0.0, cos(radians(deg)));
}
@compute @workgroup_size(64)
fn sweep(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= 357u) { return; }
    let n = vec3<f32>(0,0,1);
    var b = select(vec3<f32>(1,0,0),vec3<f32>(0,1,0), id.y < 8u && (id.y & 2u) != 0u);
    var t = cross(b,n);
    var rough = 0.32;
    let moving = direction(f32(id.x) * 0.5 - 89.0);
    let fixed_dir = direction(30.0);
    var v = select(moving, fixed_dir, (id.y & 1u) != 0u);
    var l = select(fixed_dir, moving, (id.y & 1u) != 0u);
    if (id.y >= 9u) {
        let i = 2u * ((id.y - 9u) * 357u + id.x);
        if (i+1u >= arrayLength(&measured_rays)) { return; }
        v = measured_rays[i].xyz;
        l = measured_rays[i+1u].xyz;
        let phi = measured_rays[i].w;
        b = vec3<f32>(cos(phi), sin(phi), 0.0);
        t = cross(b, n);
        let rough_override = measured_rays[i + 1u].w;
        if (rough_override > 0.0) {
            rough = rough_override;
        }
    }
    if (id.y == 8u) {
        if (id.x < 4u) {
            let axis = select(vec3<f32>(1,0,0), vec3<f32>(0,1,0), id.x >= 2u);
            let incoming = direction(select(0.0, 60.0, (id.x & 1u) != 0u));
            var sum = 0.0;
            // Equal solid angle bins in cos(theta) and phi.
            for (var i = 0u; i < 96u; i++) {
                let mu = (f32(i)+0.5) / 96.0;
                for (var j = 0u; j < 192u; j++) {
                    let phi = TAU * (f32(j)+0.5) / 192.0;
                    let out_dir = vec3<f32>(sqrt(1.0-mu*mu)*vec2<f32>(cos(phi),sin(phi)),mu);
                    sum += mu * filament_lobe(n,axis,out_dir,incoming,0.32,0.048);
                }
            }
            let fraction = sum * TAU / (96.0*192.0*incoming.z);
            samples[2u * (357u * id.y + id.x)] = vec4<f32>(fraction);
        } else {
            // Track a material point as the reflection condition changes.
            let uv = vec2<f32>(0.19, 0.04);
            let tilt = filament_tilt(uv, 0.02);
            let axis = normalize(b + tilt*t);
            let glint = filament_lobe(n, axis, moving, fixed_dir, 0.24, 0.02);
            let off_axis = filament_lobe(n, axis, moving, direction(-15.0), 0.24, 0.02);
            samples[2u*(357u*id.y+id.x)] = vec4<f32>(
                tilt, filament_tilt(uv+vec2<f32>(1.0,0.0),0.02),
                filament_tilt(uv,0.2), glint);
            samples[2u*(357u*id.y+id.x)+1u] = vec4<f32>(off_axis);
        }
        return;
    }
    let cover = select(0.6, 0.0, id.y >= 4u && id.y < 8u);
    let ior = 1.53;
    let tau0 = 0.45;
    let old_t = 1.0 - cover * (1.0 - exp(-tau0 / v.z));
    let energy = filament_budget(cover, tau0, v.z, ior);
    let key = filament_budget(cover, tau0, l.z, ior).z;
    let fuzz = 0.1 * eval_charlie_fuzz(n,v,l,0.5);
    let base = cover * eval_ggx_aniso(n,t,b,v,l,rough,0.6,sqr((ior-1.0)/(ior+1.0)));
    let fiber = key * filament_lobe(n,b,v,l,rough,0.048);
    let index = 2u * (357u * id.y + id.x);
    samples[index] = vec4<f32>(base + cover*fuzz, fiber + cover*fuzz, old_t, energy.x + energy.y);
    samples[index+1u] = energy;
}

@compute @workgroup_size(64)
fn bundle_sweep(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= 357u) { return; }
    let n = vec3<f32>(0,0,1);
    let a = vec3<f32>(1,0,0);
    let phi = f32(id.y / 2u) * 0.7853981634;
    let xy = vec2<f32>(cos(phi),sin(phi));
    let moving = direction(f32(id.x) * 0.5 - 89.0);
    let fixed_dir = direction(30.0);
    let ray = vec3<f32>(moving.x * xy, moving.z);
    let fixed_ray = vec3<f32>(fixed_dir.x * xy, fixed_dir.z);
    let v = select(ray, fixed_ray, (id.y & 1u) != 0u);
    let l = select(fixed_ray, ray, (id.y & 1u) != 0u);
    var table: array<vec4<f32>,15>;
    for (var i=0u; i<15u; i++) {
        table[i] = measured_rays[i];
    }
    let modes = bundle_lookup(table,a,n,v,l);
    let cover = 121.0/255.0;
    let tau = -log(66.0/121.0);
    let index = 2u * (357u * id.y + id.x);
    samples[index] = bundle_budget(bundle_lookup(table,a,n,v,reflect(-v,n)),a,n,v,cover,tau,v.z,1.54);
    let d = cover * bundle_lobe(modes,a,n,v,l,0.35,0.048,tau,1.54);
    samples[index+1u] = vec4<f32>(d,0,0,0);
}

// Exercise the actual production lookup and lobe across both exact director
// reversal and the half-angle branch of the measured double-angle field.
@compute @workgroup_size(64)
fn bundle_director_probe(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= 357u) { return; }
    let n = vec3<f32>(0,0,1);
    var a = select(vec3<f32>(1,0,0),vec3<f32>(-1,0,0),id.y==1u);
    if (id.y >= 2u) {
        let theta = 0.5*atan2(select(1e-6,-1e-6,id.y==3u),-1.0);
        a = vec3<f32>(cos(theta),sin(theta),0);
    }
    let v = direction(f32(id.x)*0.5-89.0);
    let fixed_ray = direction(30.0);
    let l = vec3<f32>(fixed_ray.x*0.6,fixed_ray.x*0.8,fixed_ray.z);
    var table: array<vec4<f32>,15>;
    for (var i=0u; i<15u; i++) {
        table[i] = measured_rays[i];
    }
    let groups = bundle_lookup(table,a,n,v,l);
    let cover = 121.0/255.0;
    let tau = -log(66.0/121.0);
    let index = 2u*(357u*id.y+id.x);
    samples[index] = bundle_budget(bundle_lookup(table,a,n,v,reflect(-v,n)),a,n,v,cover,tau,v.z,1.54);
    let d = cover*bundle_lobe(groups,a,n,v,l,0.35,0.048,tau,1.54);
    samples[index+1u] = vec4<f32>(d,groups[1].yzw);
}

@compute @workgroup_size(64)
fn footprint_sweep(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= 357u) { return; }
    var table: array<vec4<f32>,15>;
    for (var j=0u; j<15u; j++) {
        table[j] = measured_rays[j];
    }
    let i = 357u * id.y + id.x;
    let start = 16u + 4u*i;
    let p = measured_rays[start];
    let dy = measured_rays[start+1u].xy;
    let v = measured_rays[start+2u].xyz;
    let l = measured_rays[start+3u].xyz;
    let n = vec3<f32>(0,0,1);
    let axis = vec3<f32>(1,0,0);
    let wave = stitch_signal(p.xy,p.zw,dy);
    let filter_data = vec3<f32>(measured_rays[15].xy,wave);
    let cover = 121.0/255.0;
    let tau = -log(66.0/121.0);
    samples[2u*i] = filtered_budget(table,axis,n,v,cover,tau,v.z,1.54,filter_data);
    let d = cover * filtered_lobe(table,axis,n,v,l,0.35,0.048,tau,1.54,filter_data);
    samples[2u*i+1u] = vec4<f32>(d,wave,0,0);
}
