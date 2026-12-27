//! Optional #223 static target-only replay, consuming a fresh #218 verified
//! bind-mesh receipt. This does not deform the mesh or replace ProductDocument
//! WearState, wardrobe caching, friction, contact or a physical solver.
use crate::regional_fit::{self,Binding,VerifiedFit};
use reachin_core::{fabric::Source,regional_strain::{self,ReferenceInterval},sizing::{Region,Size}};
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use glam::DVec3;
use std::{collections::{BTreeMap,BTreeSet},path::Path};
const VERSION:u32=1;
const MAX_REQUEST:usize=4*1024*1024;
const TOL:f64=1e-9;
const AXIS_TOL:f64=1e-12;

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame { origin_m:[f64;3],axis:[f64;3],source:Source }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
enum Role { Top,Heel,Toe,Local }
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor { id:String,role:Role,region:Region,reference_mm:f64,source:Source }
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case",deny_unknown_fields)]
enum Control {
    Displacement {mm:f64},
    RelativeSlip {mm:f64},
}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Override { anchor:String,control:Control }
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct SurfaceTarget { region:Region,reference:ReferenceInterval,surface_mm:f64,#[serde(default)] projection_mm:Option<f64> }
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Accumulation { source_region:Region,reference:ReferenceInterval,destination_region:Region }
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Targets {
    source:Source,
    #[serde(default)] wear_height_mm:Option<f64>,
    #[serde(default)] axial:Option<Control>,
    #[serde(default)] twist_deg:Option<f64>,
    #[serde(default)] heel_offset_mm:Option<f64>,
    #[serde(default)] toe_allowance_mm:Option<f64>,
    #[serde(default)] cuff_roll_mm:Option<f64>,
    #[serde(default)] fixed:Vec<String>,
    #[serde(default)] overrides:Vec<Override>,
    #[serde(default)] surface:Vec<SurfaceTarget>,
    #[serde(default)] accumulation:Vec<Accumulation>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(tag="op",rename_all="snake_case",deny_unknown_fields)]
enum Command { Set {id:String,targets:Targets}, Reset {id:String} }
impl Command { fn id(&self)->&str{match self{Self::Set{id,..}|Self::Reset{id}=>id}} }
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version:u32,
    binding:Binding,
    fit_request_sha256:String,
    expected_reference_length_mm:f64,
    frame:Frame,
    anchors:Vec<Anchor>,
    baseline:Targets,
    commands:Vec<Command>,
}

fn finite(x:f64)->Result<f64,String>{if x==0.||x.is_normal(){Ok(x)}else{Err("nonfinite or unrepresentable target value".into())}}
fn positive(x:f64)->Result<f64,String>{if finite(x)?>0.{Ok(x)}else{Err("target value must be positive".into())}}
fn nonnegative(x:f64)->Result<f64,String>{if finite(x)? >=0.{Ok(x)}else{Err("target value must be nonnegative".into())}}
fn add(a:f64,b:f64)->Result<f64,String>{finite(a+b)}
fn equal(a:f64,b:f64)->bool{a.is_finite()&&b.is_finite()&&(if a==0.{b==0.}else{(b/a-1.).abs()<=TOL})}
fn valid_id(id:&str)->bool{!id.is_empty()&&id.len()<=128&&!id.chars().any(|c|c.is_control()||c.is_whitespace())}
impl Control{fn check(self)->Result<(),String>{match self{Self::Displacement{mm}|Self::RelativeSlip{mm}=>{finite(mm)?;Ok(())}}}}

fn selected_size(fit:&VerifiedFit)->Result<&Size,String>{
    fit.size_chart.input().sizes.iter().find(|s|s.key==fit.regional.input.size).map(|s|&s.data).ok_or("missing verified rest size".into())
}
fn region_index(fit:&VerifiedFit,region:Region)->Result<usize,String>{
    fit.regional.regions.iter().position(|r|r.rest.dimensions.region==region).ok_or("unknown reference region".into())
}
fn region_length(fit:&VerifiedFit,region:Region)->Result<f64,String>{positive(fit.regional.regions[region_index(fit,region)?].rest.dimensions.length_mm)}
fn checked_interval(fit:&VerifiedFit,region:Region,r:ReferenceInterval)->Result<f64,String>{
    let start=nonnegative(r.start_mm)?;let end=positive(r.end_mm)?;
    if start>=end||end>region_length(fit,region)?{return Err("reversed or out-of-domain target reference interval".into());}
    positive(end-start)
}

struct AnchorEvidence{point:Option<Value>,coordinate_mm:Option<f64>,reason:&'static str}
fn same_endpoint(a:&Value,b:&Value)->bool{
    a["output_vertex"]==b["output_vertex"] || (a["source_support"]==b["source_support"]&&a["position_m"]==b["position_m"])
}
fn observed_anchor(fit:&VerifiedFit,anchor:&Anchor,axis:DVec3,origin:DVec3)->AnchorEvidence{
    // Only exact endpoints of verified source paths. Never a nearest location,
    // interpolation, world-height heuristic or projected displacement as slip.
    let mut point=None::<Value>;
    let Some(rows)=fit.value["observations"].as_array() else {
        return AnchorEvidence{point:None,coordinate_mm:None,reason:"no_verified_observation"};
    };
    for row in rows{
        if row["region"]!=json!(anchor.region){continue;}
        let Some(points)=row["axial_points"].as_array() else {continue;};
        let reference=&row["reference"];
        let candidate=if reference["start_mm"].as_f64()==Some(anchor.reference_mm){points.first()}
            else if reference["end_mm"].as_f64()==Some(anchor.reference_mm){points.last()}else{None};
        if let Some(candidate)=candidate{
            if point.as_ref().is_some_and(|p|!same_endpoint(p,candidate)){
                return AnchorEvidence{point:None,coordinate_mm:None,reason:"ambiguous_reference_endpoint"};
            }
            point=Some(candidate.clone());
        }
    }
    let Some(point)=point else {return AnchorEvidence{point:None,coordinate_mm:None,reason:"no_exact_generated_endpoint"};};
    let Ok(position)=serde_json::from_value::<[f64;3]>(point["position_m"].clone())else{
        return AnchorEvidence{point:None,coordinate_mm:None,reason:"missing_verified_position"};
    };
    let coordinate=(DVec3::from_array(position)-origin).dot(axis)*1000.;
    if !coordinate.is_finite(){return AnchorEvidence{point:Some(point),coordinate_mm:None,reason:"frame_coordinate_unrepresentable"};}
    AnchorEvidence{point:Some(point),coordinate_mm:Some(coordinate),reason:"measured_on_same_generated_bind_endpoint"}
}

struct Context<'a>{plan:&'a Plan,fit:&'a VerifiedFit,size:&'a Size,reference:f64,axis:DVec3,anchors:BTreeMap<String,AnchorEvidence>}
fn context<'a>(plan:&'a Plan,fit:&'a VerifiedFit)->Result<Context<'a>,String>{
    if plan.version!=VERSION{return Err("unsupported static wear target version".into());}
    if plan.binding!=fit.binding||plan.fit_request_sha256!=fit.request_sha256{return Err("stale or foreign verified regional-fit binding".into());}
    let reference=positive(fit.regional.reference_length_mm.reference.ok_or("unknown immutable reference length")?)?;
    if !equal(reference,positive(plan.expected_reference_length_mm)?){return Err("static target reference length differs from selected verified rest chart".into());}
    if plan.commands.len()>64||plan.anchors.len()>64{return Err("too many static target commands or anchors".into());}
    let size=selected_size(fit)?;
    let ax=DVec3::from_array(plan.frame.axis);let norm=ax.length();
    let origin=DVec3::from_array(plan.frame.origin_m);
    if !norm.is_finite()||(norm-1.).abs()>AXIS_TOL||!origin.is_finite(){return Err("target frame requires finite origin and explicit unit axis".into());}
    let axis=ax/norm;
    let mut roles=BTreeSet::new();let mut anchors=BTreeMap::new();
    for a in &plan.anchors{
        if !valid_id(&a.id)||nonnegative(a.reference_mm)?>region_length(fit,a.region)?{return Err("invalid anchor identity or reference coordinate".into());}
        let role_index=match a.role{Role::Local=>None,Role::Top=>Some(0),Role::Heel=>Some(1),Role::Toe=>Some(2)};
        if role_index.is_some_and(|r|!roles.insert(r)){return Err("duplicate nominal anchor role".into());}
        // These are caller-named product reference roles, not anatomical observations.
        if match a.role{
            Role::Top=>a.region!=Region::Cuff||a.reference_mm!=region_length(fit,Region::Cuff)?,
            Role::Heel=>a.region!=Region::Foot||a.reference_mm!=size.heel_position_mm,
            Role::Toe=>a.region!=Region::Foot||a.reference_mm!=0.,Role::Local=>false,
        }{return Err("nominal anchor role does not match selected rest chart".into());}
        if anchors.insert(a.id.clone(),observed_anchor(fit,a,axis,origin)).is_some(){return Err("duplicate nominal anchor ID".into());}
    }
    let mut ids=BTreeSet::new();ids.insert("baseline".to_string());
    for command in &plan.commands{if !valid_id(command.id())||!ids.insert(command.id().to_string()){return Err("duplicate or invalid command ID".into());}}
    Ok(Context{plan,fit,size,reference,axis,anchors})
}

// Projection is an axis-dependent scalar arc length. The target is declared
// on the plan frame axis. A fresh #218 observation uses its own explicit
// axis; only equal directions up to sign (absolute edge projections) compare.
fn verified_projection_axis(ctx:&Context<'_>,target:&SurfaceTarget)->Result<Option<[f64;3]>,String>{
    let Some(rows)=ctx.fit.value["observations"].as_array()else{return Ok(None);};
    let mut matched=rows.iter().filter(|r|r["region"]==json!(target.region)
        &&r["reference"]["start_mm"].as_f64()==Some(target.reference.start_mm)
        &&r["reference"]["end_mm"].as_f64()==Some(target.reference.end_mm));
    let Some(r)=matched.next()else{return Ok(None);};
    if matched.next().is_some(){return Err("ambiguous verified projection axis".into());}
    let axis:[f64;3]=serde_json::from_value(r["projection_axis_used"].clone()).map_err(|_|"invalid verified projection axis")?;
    let norm=DVec3::from_array(axis).length();
    if !norm.is_finite()||(norm-1.).abs()>AXIS_TOL{return Err("invalid verified unit projection axis".into());}
    Ok(Some(axis))
}
fn same_unoriented_axis(a:DVec3,b:DVec3)->bool{
    (a-b).length()<=AXIS_TOL||(a+b).length()<=AXIS_TOL
}

fn interval_report(ctx:&Context<'_>,target:&SurfaceTarget)->Result<Value,String>{
    let len=checked_interval(ctx.fit,target.region,target.reference)?;
    let desired=positive(target.surface_mm)?;
    if let Some(p) = target.projection_mm
        && nonnegative(p)? > desired
    {
        return Err("target projection exceeds target surface path".into());
    }
    let stretch=positive(desired/len)?;
    let index=region_index(ctx.fit,target.region)?;
    let region=&ctx.fit.regional.regions[index];
    // Reuse only an already declared geometric window. It is not a material
    // constitutive or physical feasibility criterion.
    let target_limit=match ctx.fit.regional.input.regions[index].limits{
        Some(l) if stretch<l.axial_min=>regional_strain::LimitStatus::Below,
        Some(l) if stretch>l.axial_max=>regional_strain::LimitStatus::Above,
        Some(_)=>regional_strain::LimitStatus::Within,
        None=>regional_strain::LimitStatus::Unknown,
    };
    let actual=region.segments.iter().find(|s|s.input.reference==target.reference);
    let surface=actual.and_then(|s|s.axial_surface_mm);
    let projection=actual.and_then(|s|s.projected_axial_mm);
    let actual_axis=if actual.is_some(){verified_projection_axis(ctx,target)?}else{None};
    let projection_status = match (target.projection_mm, actual, projection.zip(actual_axis)) {
        (None, _, _) => "not_requested",
        (_, None, _) => "no_exact_generated_interval",
        (_, _, None) => "no_verified_projection",
        (_, _, Some((_, axis))) if same_unoriented_axis(ctx.axis, DVec3::from_array(axis)) => {
            "same_explicit_axis"
        }
        _ => "axis_mismatch",
    };
    let projection_deviation=if projection_status=="same_explicit_axis"{
        projection.zip(target.projection_mm).map(|(x,y)|x-y)
    }else{None};
    Ok(json!({"target":target,"target_axial_stretch":stretch,"target_axial_limit":target_limit,
        "actual_status":if surface.is_some(){"exact_verified_generated_interval"}else{"no_exact_generated_interval"},
        "actual_surface_mm":surface,"actual_projection_mm":projection,"actual_axial_stretch":actual.and_then(|s|s.axial_stretch),
        "target_projection_axis_used":ctx.axis.to_array(),"actual_projection_axis_used":actual_axis,
        "projection_comparison_status":projection_status,
        "surface_deviation_actual_minus_target_mm":surface.map(|x|x-desired),
        "projection_deviation_actual_minus_target_mm":projection_deviation}))
}

fn reference_partition(ctx:&Context<'_>,t:&Targets)->Result<(Value,Vec<Value>),String>{
    if t.surface.len()+t.accumulation.len()>256{return Err("too many target reference intervals".into());}
    let mut partitions=Vec::new();let mut observations=Vec::new();
    for s in &t.surface{observations.push(interval_report(ctx,s)?);}
    for a in &t.accumulation{checked_interval(ctx.fit,a.source_region,a.reference)?;region_index(ctx.fit,a.destination_region)?;}
    let (mut surface_total,mut reserve_total,mut gap_total)=(0.,0.,0.);
    for r in &ctx.fit.regional.regions{
        let region=r.rest.dimensions.region;let full=positive(r.rest.dimensions.length_mm)?;
        let mut entries=Vec::new();
        for s in t.surface.iter().filter(|s|s.region==region){entries.push((s.reference,false));}
        for a in t.accumulation.iter().filter(|a|a.source_region==region){entries.push((a.reference,true));}
        entries.sort_by(|a,b|a.0.start_mm.total_cmp(&b.0.start_mm));
        let (mut laid,mut reserved,mut gap,mut at)=(0.,0.,0.,0.);
        let mut gaps=Vec::new();
        for (interval,accumulation) in entries{
            if interval.start_mm<at{return Err(format!("overlapping surface/accumulation target in {region:?}"));}
            if interval.start_mm>at{
                gaps.push(ReferenceInterval{start_mm:at,end_mm:interval.start_mm});gap=add(gap,interval.start_mm-at)?;
            }
            let len=positive(interval.end_mm-interval.start_mm)?;
            if accumulation{reserved=add(reserved,len)?;}else{laid=add(laid,len)?;}
            at=interval.end_mm;
        }
        if at<full{gaps.push(ReferenceInterval{start_mm:at,end_mm:full});gap=add(gap,full-at)?;}
        if !equal(full,add(add(laid,reserved)?,gap)?){return Err("target reference region closure error".into());}
        surface_total=add(surface_total,laid)?;reserve_total=add(reserve_total,reserved)?;gap_total=add(gap_total,gap)?;
        partitions.push(json!({"region":region,"reference_mm":full,"target_laid_out_reference_mm":laid,
            "target_reserved_accumulation_reference_mm":reserved,"target_unassigned_reference_mm":gap,
            "unassigned_reference_intervals":gaps,"actual_verified_reference":r.reference_length_mm}));
    }
    if !equal(ctx.reference,add(add(surface_total,reserve_total)?,gap_total)?){return Err("target whole reference closure error".into());}
    Ok((json!({"reference_mm":ctx.reference,"target_laid_out_reference_mm":surface_total,
        "target_reserved_accumulation_reference_mm":reserve_total,"target_unassigned_reference_mm":gap_total,
        "regions":partitions,"reserved_intervals":t.accumulation,
        "accumulation_status":"reserved_reference_for_future_fold_solver_not_deformed",
        "target_material_allocation":"unknown_no_new_area_effective_yarn_length_or_mass_assignment"}),observations))
}

fn resolved_anchors(ctx:&Context<'_>,targets:&Targets)->Result<Vec<Value>,String>{
    let mut fixed=BTreeSet::new();let mut overrides=BTreeMap::new();
    for id in &targets.fixed{if !ctx.anchors.contains_key(id)||!fixed.insert(id.as_str()){return Err("invalid or duplicate fixed anchor target".into());}}
    for o in &targets.overrides{
        o.control.check()?;
        if !ctx.anchors.contains_key(&o.anchor)||overrides.insert(o.anchor.as_str(),o.control).is_some(){return Err("invalid or duplicate local anchor target".into());}
    }
    let mut out=Vec::new();
    for anchor in &ctx.plan.anchors{
        let evidence=&ctx.anchors[&anchor.id];
        let (role_rule,role_control)=match anchor.role{
            Role::Heel=>("heel_role",targets.heel_offset_mm.map(|mm|Control::Displacement{mm})),
            // An absolute height is convertible to a displacement only with
            // the caller's explicit frame and an exact observed top endpoint.
            Role::Top=>("height_role",targets.wear_height_mm.zip(evidence.coordinate_mm)
                .map(|(t,a)|finite(t-a).map(|mm|Control::Displacement{mm})).transpose()?),
            _=>("no_role",None),
        };
        let candidates=[("fixed",fixed.contains(anchor.id.as_str()).then_some(Control::Displacement{mm:0.})),
            ("local_override",overrides.get(anchor.id.as_str()).copied()),(role_rule,role_control),("global_axial",targets.axial)];
        let chosen=candidates.iter().position(|(_,v)|v.is_some());
        let effective=chosen.and_then(|i|candidates[i].1);
        let priority=chosen.map(|i|candidates[i].0);
        let suppressed:Vec<_>=candidates.iter().enumerate().filter_map(|(i,(rule,control))|{
            if chosen.is_some_and(|selected|i>selected){control.map(|c|json!({"rule":rule,"control":c,"reason":"higher_priority_target_not_combined"}))}else{None}
        }).collect();
        // Same bind mesh and exact endpoint have zero coordinate displacement
        // from their own baseline. This does not measure physical slip/force.
        let baseline_displacement=evidence.point.as_ref().map(|_|0.);
        let deviation=match effective{Some(Control::Displacement{mm})=>baseline_displacement.map(|a|a-mm),_=>None};
        let status=match effective{
            Some(Control::RelativeSlip{..})=>"relative_slip_unobserved_in_static_bind_mesh",
            Some(Control::Displacement{..}) if deviation.is_some()=>"compared_to_unchanged_bind_baseline_not_applied",
            Some(_)=>"target_only_no_exact_endpoint",None=>"no_anchor_control",
        };
        out.push(json!({"anchor":anchor,"effective_control":effective,"priority":priority,"suppressed_controls":suppressed,
            "actual_endpoint_status":evidence.reason,"actual_endpoint":evidence.point,"actual_bind_axial_coordinate_mm":evidence.coordinate_mm,
            "actual_bind_displacement_mm":baseline_displacement,"actual_relative_slip_mm":Value::Null,"displacement_deviation_actual_minus_target_mm":deviation,
            "status":status}));
    }
    Ok(out)
}

fn resolve(ctx:&Context<'_>,targets:&Targets)->Result<Value,String>{
    if let Some(c)=targets.axial{c.check()?;}
    if let Some(x)=targets.wear_height_mm{nonnegative(x)?;}
    for x in [targets.twist_deg,targets.heel_offset_mm].into_iter().flatten(){finite(x)?;}
    if let Some(x) = targets.toe_allowance_mm
        && nonnegative(x)? >= ctx.size.heel_position_mm
    {
        return Err("toe allowance target exceeds immutable foot/heel reference".into());
    }
    if let Some(x) = targets.cuff_roll_mm
        && nonnegative(x)? > region_length(ctx.fit,Region::Cuff)?
    {
        return Err("cuff roll target exceeds immutable cuff reference".into());
    }
    let (partition,intervals)=reference_partition(ctx,targets)?;
    let anchors=resolved_anchors(ctx,targets)?;
    let top=ctx.plan.anchors.iter().find(|a|a.role==Role::Top);
    let actual_height=top.and_then(|a|ctx.anchors[&a.id].coordinate_mm);
    let height_deviation=actual_height.zip(targets.wear_height_mm).map(|(a,t)|a-t).map(finite).transpose()?;
    let fixed_height_conflict=top.is_some_and(|a|targets.fixed.contains(&a.id))&&height_deviation.is_some_and(|d|d.abs()>1e-9);
    let mut pending=Vec::new();
    if targets.wear_height_mm.is_some()&&actual_height.is_none(){pending.push("height_has_no_exact_observed_top_endpoint");}
    if fixed_height_conflict{pending.push("fixed_top_anchor_has_priority_over_conflicting_height_target");}
    if anchors.iter().any(|a|a["suppressed_controls"].as_array().is_some_and(|s|s.iter().any(|x|x["rule"]=="height_role"))){
        pending.push("higher_priority_anchor_control_suppresses_height_role");
    }
    if targets.twist_deg.is_some(){pending.push("twist_not_measured_or_applied");}
    if targets.heel_offset_mm.is_some()&&!ctx.plan.anchors.iter().any(|a|a.role==Role::Heel){pending.push("heel_target_has_no_declared_anchor");}
    if targets.toe_allowance_mm.is_some(){pending.push("toe_allowance_target_not_measured");}
    if targets.cuff_roll_mm.is_some_and(|x|x>0.){pending.push("cuff_roll_not_deformed_or_subtracted_from_reference");}
    if !targets.accumulation.is_empty(){pending.push("reserved_accumulation_requires_future_fold_solver");}
    if anchors.iter().any(|a|a["status"]=="relative_slip_unobserved_in_static_bind_mesh"){pending.push("relative_slip_requires_changed_correspondence_not_world_height");}
    if anchors.iter().any(|a|a["status"]=="target_only_no_exact_endpoint"){pending.push("unobserved_anchor_control");}
    if intervals.iter().any(|s|s["actual_status"]=="no_exact_generated_interval"){pending.push("unobserved_target_interval");}
    if intervals.iter().any(|s|s["projection_comparison_status"]=="axis_mismatch"){
        pending.push("target_projection_axis_differs_from_verified_path_axis");
    }
    if intervals.iter().any(|s|s["projection_comparison_status"]=="no_verified_projection"){
        pending.push("target_projection_has_no_verified_axis_or_value");
    }
    if intervals.iter().any(|s|s["target_axial_limit"]=="below"||s["target_axial_limit"]=="above"){
        pending.push("target_axial_stretch_outside_explicit_geometric_window");
    }
    Ok(json!({"targets":targets,"reference_partition":partition,"interval_comparisons":intervals,"anchors":anchors,
        "height":{"target_mm":targets.wear_height_mm,"actual_bind_axial_coordinate_mm":actual_height,"actual_minus_target_mm":height_deviation,
            "fixed_anchor_priority_conflict":fixed_height_conflict,"frame":"explicit caller axis/origin; not body height inferred from world coordinates"},
        "twist":{"target_deg":targets.twist_deg,"actual_deg":Value::Null},
        "toe_allowance":{"target_mm":targets.toe_allowance_mm,"immutable_nominal_rest_mm":ctx.size.toe_allowance_mm,
            "nominal_reference_minus_target_mm":targets.toe_allowance_mm.map(|x|ctx.size.toe_allowance_mm-x),"actual_mm":Value::Null},
        "cuff_roll":{"target_mm":targets.cuff_roll_mm,"actual_mm":Value::Null},"pending_or_conflicting_constraints":pending,
        "physical_feasibility":"unknown_not_solving_contact_or_deformation"}))
}

/// Execute target-only command replay against one freshly verified #218 bind
/// mesh. A semantic rejection preserves the previous in-memory target state;
/// no state mutates the original package, model, material or host.
fn replay(plan:&Plan,fit:&VerifiedFit,plan_sha:String)->Result<Value,String>{
    let ctx=context(plan,fit)?;
    let baseline=resolve(&ctx,&plan.baseline).map_err(|e|format!("invalid baseline targets: {e}"))?;
    let mut effective_id="baseline".to_string();
    let mut effective=baseline.clone();
    let mut events=Vec::new();
    for command in &plan.commands{
        let proposed=match command{Command::Reset{..}=>Ok(baseline.clone()),Command::Set{targets,..}=>resolve(&ctx,targets)};
        let before=effective_id.clone();
        match proposed{
            Ok(next)=>{effective_id=command.id().into();effective=next;events.push(json!({"id":command.id(),"accepted":true,
                "previous_effective":before,"effective_after":effective_id,"resolution":effective}));},
            Err(reason)=>events.push(json!({"id":command.id(),"accepted":false,"previous_effective":before,
                "effective_after":effective_id,"reason":reason,"preserved_resolution":effective})),
        }
    }
    Ok(json!({"version":VERSION,"binding":fit.binding,"fit_request_sha256":fit.request_sha256,"plan_sha256":plan_sha,
        "source_hashes":fit.value["source_hashes"],"plan":plan,"axis_used":ctx.axis.to_array(),
        "immutable_reference":{"declared_chart_mm":ctx.reference,"resolved_legacy_rest_length_mm":fit.legacy_rest_length_mm,
            "declared_matches_legacy":equal(ctx.reference,fit.legacy_rest_length_mm),"resolved_cut":fit.cut,
            "actual_verified_reference_length_mm":fit.regional.reference_length_mm,"actual_verified_reference_area_m2":fit.regional.reference_area_m2,
            "actual_verified_effective_length_m":fit.regional.effective_length_m,"actual_verified_retained_g":fit.regional.retained_g,
            "material_source":fit.regional.material_source,"material_asset":fit.value["material_asset"]},
        "baseline":baseline,"events":events,"effective_id":effective_id,"effective_resolution":effective,
        "scope":"static target analysis and pure report replay on a single unchanged generated bind asset; not applied deformation, cache, actual slip, contact, force or pressure"}))
}

pub fn write_report(package:&Path,fit_input:&Path,input:&Path,out:&Path)->Result<(),String>{
    let raw=regional_fit::bounded_read(input,MAX_REQUEST)?;
    let plan:Plan=regional_fit::parse(&raw)?;
    let fit=regional_fit::verified_fit(package,fit_input)?;
    let report=replay(&plan,&fit,regional_fit::sha(&raw))?;
    regional_fit::publish_json(out,&report)
}
