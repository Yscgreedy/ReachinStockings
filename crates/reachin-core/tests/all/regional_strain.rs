use reachin_core::{
    Recipe,
    fabric::{Construction,Fabric,FabricUse,Fiber,Role,Source,Strand,Yarn},
    industrial::Covering,
    mass_ledger::{self, Area,AreaBasis,AreaUnit,CountBasis,FeedInput,LedgerReceipt,Length,LengthBasis,LengthUnit,Losses,MassBoundary,Ratio,StrandInput},
    product::AssetRef,
    regional_strain::{self, AreaSplit,Input,LimitStatus,Limits,MappingStatus,MaterialAllocation,ReferenceInterval,RegionInput,RegionShare,SegmentInput,Split,StrandPartition},
    sizing::{Region,SizeChart},
    strain::Reference,
    yarn_count::{System,YarnCount},
};

const CHART:&str=include_str!("../../../../validation/sizing-v1/chart.json");
fn chart()->SizeChart { serde_json::from_str(CHART).unwrap() }
fn length(v:f64)->Length { Length { value:v,unit:LengthUnit::Mm,source:Source::Nominal } }
fn area(v:f64)->Area { Area { value:v,unit:AreaUnit::Mm2,basis:AreaBasis::RelaxedMaterial,source:Source::Nominal } }
fn scalar(v:f64)->Ratio { Ratio { value:v,source:Source::Nominal } }
fn limits()->Limits { Limits { axial_min:0.8,axial_max:1.2,hoop_min:0.8,hoop_max:1.2,max_abs_shear:0.5,source:Source::Nominal } }
fn mapped(start:f64,end:f64,axial:f64,hoop:f64,projection:f64,shear:f64)->SegmentInput {
    SegmentInput { reference:ReferenceInterval {start_mm:start,end_mm:end},source:Source::Nominal,
        axial_surface:Some(length(axial)),hoop_surface:Some(length(hoop)),projected_axial:Some(length(projection)),shear_cos:Some(scalar(shear)) }
}
fn plan(chart:&SizeChart,size:usize,body:usize)->Input {
    let c=chart.input();
    let s=&c.sizes[size];
    let b=&c.body_table.data.bodies[body];
    Input {version:regional_strain::VERSION,size:s.key.clone(),body:b.key.clone(),
        regions:std::array::from_fn(|i| {
            let r=s.data.regions[i].dimensions;
            let target=b.data[i];
            RegionInput { region:r.region,reference_area:Some(area(r.length_mm*r.circumference_mm)),
                area_split:AreaSplit::UniformAxial {source:Source::Nominal},limits:Some(limits()),
                // This is an explicit planar synthetic correspondence. The API
                // does NOT turn chart body dimensions into observations.
                segments:vec![mapped(0.,r.length_mm,target.length_mm,target.circumference_mm,target.length_mm,0.)] }
        }),material:MaterialAllocation::UniformReferenceArea {source:Source::Nominal} }
}
fn source(input:&Input,missing_second:bool)->LedgerReceipt {
    source_fixture(input,missing_second,false)
}
fn source_fixture(input:&Input,missing_second:bool,unused_second:bool)->LedgerReceipt {
    let total:f64=input.regions.iter().map(|r| r.reference_area.unwrap().value).sum();
    let roles=[Role::Ground,Role::Reinforcement];
    let fabric=Fabric::try_from(roles.iter().enumerate().map(|(i,&role)| {
        let strand=Strand { source:Source::Nominal,count:YarnCount::new((i+1) as f64*20.,System::Tex).unwrap(),
            construction:Construction::Spun {staple_length_mm:None},fibers:vec![Fiber {material:"explicit-test".into(),mass_fraction:1.,density:None}] };
        FabricUse {role,yarn:Yarn {covering:Covering::Plain,strands:vec![strand]}}
    }).collect::<Vec<_>>()).unwrap();
    let feeds=roles.iter().enumerate().map(|(i,&role)| FeedInput { role,covering:Covering::Plain,
        strands:vec![if i==1&&unused_second { StrandInput::Unused {source:Source::Nominal} } else {
            StrandInput::Active {boundary:MassBoundary::Supplied,count:CountBasis::AuthoredFinished,
            length:LengthBasis::Plain { effective:if i==1&&missing_second { None } else { Some(Length {value:100./(i+1) as f64,unit:LengthUnit::M,source:Source::Nominal}) } },
            losses:Losses {plying:None,processing:Some(scalar(0.))} }
        }] }).collect();
    mass_ledger::evaluate(&fabric,&mass_ledger::LedgerInput { version:mass_ledger::LEDGER_VERSION,area:Some(area(total)),feeds }).unwrap()
}
fn close(a:Option<f64>,b:f64) { let a=a.unwrap(); assert!((a-b).abs()<=1e-9*b.abs().max(1.),"{a} vs {b}"); }
fn closed(s:Split) { close(s.reference,s.mapped.unwrap()+s.unresolved.unwrap()); }
fn calf300()->SizeChart {
    let mut c=chart().input().clone();
    let r=&mut c.sizes[0].data.regions;
    r[2].dimensions.length_mm=300.;
    let mut at=0.;
    for region in r { region.dimensions.start_mm=at; at+=region.dimensions.length_mm; }
    SizeChart::try_from(c).unwrap()
}

#[test]
fn reference_300_projection_220_has_three_distinct_meanings() {
    let chart=calf300();
    let mut input=plan(&chart,0,0);
    let ledger=source(&input,false);
    let hoop=chart.input().sizes[0].data.regions[2].dimensions.circumference_mm;
    let expected_ref_area=300.*hoop/1e6;
    let calf_share=expected_ref_area/ledger.area_m2.unwrap();
    for (r,a,p,lambda,unallocated,projection_gap) in [
        (300.,220.,220.,220./300.,0.,0.),
        (220.,220.,220.,1.,80.,0.),
        (300.,300.,220.,1.,0.,80.),
    ] {
        input.regions[2].segments=vec![mapped(0.,r,a,hoop,p,0.)];
        let report=regional_strain::evaluate(&chart,&input,Some(&ledger)).unwrap();
        let c=&report.regions[2];
        close(c.reference_length_mm.reference,300.);
        close(c.reference_length_mm.mapped,r);
        close(c.reference_length_mm.unresolved,unallocated);
        close(c.segments[0].axial_stretch,lambda);
        close(c.segments[0].axial_engineering_strain,lambda-1.);
        close(c.segments[0].hoop_stretch,1.);
        close(c.segments[0].area_ratio,lambda);
        close(c.segments[0].projection_gap_mm,projection_gap);
        assert_eq!(c.segments[0].axial_limit,if lambda<0.8 { LimitStatus::Below } else { LimitStatus::Within });
        close(c.reference_area_m2.reference,expected_ref_area);
        close(c.reference_area_m2.unresolved,expected_ref_area*unallocated/300.);
        close(c.effective_length_m.reference,150.*calf_share);
        close(c.effective_length_m.unresolved,150.*calf_share*unallocated/300.);
        close(c.retained_g.reference,4.*calf_share);
        close(c.retained_g.unresolved,4.*calf_share*unallocated/300.);
        closed(c.reference_area_m2); closed(c.retained_g); closed(c.effective_length_m);
        close(report.retained_g.reference,4.); close(report.effective_length_m.reference,150.);
        closed(report.reference_length_mm); closed(report.reference_area_m2); closed(report.retained_g); closed(report.effective_length_m);
        assert_eq!(c.uncovered_reference.len(),if unallocated>0. {1} else {0});
        assert!(report.max_relative_closure_error<=1e-9);
    }
}

#[test]
fn three_sizes_three_body_tables_preserve_the_same_selected_reference_domain() {
    let chart=chart();
    let before=serde_json::to_string(&chart).unwrap();
    let mut cases=0;
    for si in 0..3 {
        let mut baseline=None;
        for bi in 0..3 {
            let p=plan(&chart,si,bi);
            let ledger=source(&p,false);
            let r=regional_strain::evaluate(&chart,&p,Some(&ledger)).unwrap();
            assert_eq!(r.regions.len(),6);
            for c in &r.regions {
                close(c.segments[0].axial_stretch,c.body.length_mm/c.rest.dimensions.length_mm);
                close(c.segments[0].hoop_stretch,c.body.circumference_mm/c.rest.dimensions.circumference_mm);
                close(c.reference_length_mm.unresolved,0.);
                close(c.reference_area_m2.unresolved,0.);
                close(c.retained_g.unresolved,0.);
                closed(c.reference_area_m2); closed(c.effective_length_m); closed(c.retained_g);
            }
            let current:Vec<_>=r.regions.iter().map(|x| (x.rest,x.reference_area_m2,x.effective_length_m,x.retained_g)).collect();
            if let Some(expected)=&baseline { assert_eq!(&current,expected); } else { baseline=Some(current); }
            close(r.retained_g.reference,4.); close(r.effective_length_m.reference,150.);
            closed(r.reference_area_m2); closed(r.retained_g); closed(r.effective_length_m);
            assert!(r.max_relative_closure_error<=1e-9);
            assert_eq!(r.material_source.as_ref(),Some(&ledger));
            cases+=1;
        }
    }
    assert_eq!(cases,9);
    assert_eq!(serde_json::to_string(&chart).unwrap(),before);
}

#[test]
fn explicit_strand_assignment_handles_nonuniform_material_and_distinct_unknowns() {
    let c=calf300();
    let mut p=plan(&c,0,0);
    let source=source(&p,false);
    let hoop=p.regions[2].segments[0].hoop_surface.unwrap().value;
    p.regions[2].segments=vec![mapped(0.,220.,220.,hoop,220.,0.)];
    // Region area evidence is deliberately absent; the assigned strand shares
    // are independent explicit inputs, not inferred from a uniform surface.
    p.regions[2].area_split=AreaSplit::Unknown;
    let build=|mapped_fraction| MaterialAllocation::Assigned { source:Source::Nominal,rows:vec![
        StrandPartition {feed:0,strand:0,regions:std::array::from_fn(|i| RegionShare {reference_fraction:if i==2 {1.} else {0.},mapped_fraction:if i==2 {mapped_fraction} else {None} })},
        StrandPartition {feed:1,strand:0,regions:std::array::from_fn(|i| RegionShare {reference_fraction:if i==5 {1.} else {0.},mapped_fraction:None })},
    ] };
    p.material=build(Some(0.25));
    let r=regional_strain::evaluate(&c,&p,Some(&source)).unwrap();
    close(r.regions[2].retained_g.reference,2.);
    close(r.regions[2].retained_g.mapped,0.5);
    close(r.regions[2].retained_g.unresolved,1.5);
    close(r.regions[2].effective_length_m.mapped,25.);
    close(r.regions[5].retained_g.mapped,2.);
    close(r.retained_g.mapped,2.5); close(r.retained_g.unresolved,1.5);
    assert_eq!(r.regions[2].reference_area_m2.mapped,None);
    p.material=build(None);
    let r=regional_strain::evaluate(&c,&p,Some(&source)).unwrap();
    close(r.regions[2].retained_g.reference,2.);
    assert_eq!(r.regions[2].retained_g.mapped,None);
    assert_eq!(r.retained_g.unresolved,None);
    p.material=MaterialAllocation::Unknown;
    let r=regional_strain::evaluate(&c,&p,Some(&source)).unwrap();
    assert_eq!(r.regions[2].retained_g.reference,None);
    close(r.retained_g.reference,4.);
    assert_eq!(r.retained_g.mapped,None);
}

#[test]
fn missing_mass_and_reference_area_do_not_default_to_known_totals() {
    let c=calf300();
    let mut p=plan(&c,0,0);
    let ledger=source(&p,true);
    let r=regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    assert_eq!(r.retained_g.reference,None);
    assert_eq!(r.regions[2].retained_g.reference,None);
    assert_eq!(r.effective_length_m.reference,None);
    assert!(r.regions[2].material[0].retained_g.reference.is_some());
    assert_eq!(r.regions[2].material[1].retained_g.reference,None);
    close(r.retained_g.unresolved,0.);
    let ledger=source(&p,false);
    p.regions[1].reference_area=None;
    let r=regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    assert_eq!(r.reference_area_m2.reference,None);
    assert_eq!(r.regions[0].retained_g.reference,None);
    close(r.retained_g.reference,4.);
    assert_eq!(r.retained_g.mapped,None);
    // A known subtotal must not exceed the whole ledger just because another
    // region is unknown.
    p.regions[0].reference_area=Some(area(ledger.area_m2.unwrap()*2e6));
    assert!(regional_strain::evaluate(&c,&p,Some(&ledger)).is_err());
}

#[test]
fn gaps_are_reference_complements_not_projection_or_shear() {
    let c=calf300();
    let mut p=plan(&c,0,0);
    let ledger=source(&p,false);
    p.regions[2].segments=vec![mapped(10.,100.,108.,400.,80.,-0.6),mapped(150.,290.,112.,350.,100.,0.3)];
    let reference_area=p.regions[2].reference_area.unwrap().value;
    p.regions[2].area_split=AreaSplit::ExplicitMapped {area:area(reference_area*0.5)};
    let r=regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    let region=&r.regions[2];
    assert_eq!(region.uncovered_reference,vec![ReferenceInterval {start_mm:0.,end_mm:10.},ReferenceInterval {start_mm:100.,end_mm:150.},ReferenceInterval {start_mm:290.,end_mm:300.}]);
    close(region.reference_length_mm.mapped,230.); close(region.reference_length_mm.unresolved,70.);
    close(region.reference_area_m2.mapped,reference_area/2e6);
    close(region.segments[0].projection_gap_mm,28.);
    close(region.segments[1].projection_gap_mm,12.);
    close(region.segments[0].shear_cos,-0.6);
    assert_eq!(region.segments[0].shear_limit,LimitStatus::Above);
    let rest=region.rest.dimensions.circumference_mm;
    close(region.segments[0].area_ratio,1.2*400./rest*0.8);
    use reachin_core::thickness::{Session, ThicknessProfile};
    let profile = ThicknessProfile::coupons(false)[0].clone();
    let patch = Session::for_segment(profile, &region.segments[0]).unwrap();
    close(Some(patch.accepted().area_m2), 0.01 * 1.2 * 400. / rest * 0.8);
    use reachin_core::thickness::Control::PressurePa;
    let mut moving = Session::new(patch.profile().clone(), [1.; 2]).unwrap();
    let old = moving.apply(PressurePa(1000.)).unwrap();
    let updated = moving.restretch_segment(&region.segments[0]).unwrap();
    close(Some(updated.area_m2), patch.accepted().area_m2);
    close(Some(updated.thickness_m), patch.accepted().thickness_m * 0.8);
    close(Some(updated.work_j_m2 * updated.area_m2), old.work_j_m2 * old.area_m2);
    let mut bad = region.segments[0];
    bad.area_ratio = Some(1.2 * 400. / rest);
    assert!(moving.restretch_segment(&bad).is_err());
    assert_eq!(moving.accepted(), updated);
}

#[test]
fn missing_and_degenerate_surface_evidence_never_claims_full_strain() {
    let c=chart();
    let mut p=plan(&c,0,0);
    p.material=MaterialAllocation::Unknown;
    let mut segment=p.regions[0].segments[0];
    segment.axial_surface=None;
    segment.shear_cos=None;
    p.regions[0].segments[0]=segment;
    let r=regional_strain::evaluate(&c,&p,None).unwrap();
    let s=&r.regions[0].segments[0];
    assert_eq!(s.status,MappingStatus::Missing);
    close(Some(r.regions[0].mapped_but_missing_surface_mm),c.input().sizes[0].data.regions[0].dimensions.length_mm);
    close(r.regions[0].reference_length_mm.unresolved,0.);
    assert_eq!(s.axial_stretch,None);
    assert_eq!(s.area_ratio,None);
    assert_eq!(s.projection_gap_mm,None);
    assert!(s.hoop_stretch.is_some());
    segment.axial_surface=Some(length(0.));
    segment.projected_axial=Some(length(0.));
    segment.shear_cos=Some(scalar(0.));
    p.regions[0].segments[0]=segment;
    let r=regional_strain::evaluate(&c,&p,None).unwrap();
    let s=&r.regions[0].segments[0];
    assert_eq!(s.status,MappingStatus::Degenerate);
    close(Some(r.regions[0].mapped_but_degenerate_mm),c.input().sizes[0].data.regions[0].dimensions.length_mm);
    close(r.regions[0].reference_length_mm.unresolved,0.);
    assert_eq!(s.axial_stretch,None); assert_eq!(s.hoop_stretch,None); assert_eq!(s.area_ratio,None);
    segment.axial_surface=Some(length(240.));
    segment.shear_cos=Some(scalar(1.));
    p.regions[0].segments[0]=segment;
    let r=regional_strain::evaluate(&c,&p,None).unwrap();
    assert_eq!(r.regions[0].segments[0].status,MappingStatus::Degenerate);
    p.regions[0].segments.clear();
    let r=regional_strain::evaluate(&c,&p,None).unwrap();
    close(r.regions[0].reference_length_mm.mapped,0.);
    closed(r.regions[0].reference_length_mm);
}

#[test]
fn refuses_invalid_reference_domains_identities_units_assignments_and_impossible_projection() {
    let c=calf300();
    let p=plan(&c,0,0);
    let ledger=source(&p,false);
    let mut cases=Vec::new();
    let mut q=p.clone(); q.body.revision+=1; cases.push(q);
    let mut q=p.clone(); q.size=AssetRef {id:"alien".into(),revision:1}; cases.push(q);
    let mut q=p.clone(); q.regions[1].region=Region::Foot; cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].reference.start_mm=f64::NAN; cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].reference.end_mm=0.; cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].reference.end_mm+=1.; cases.push(q);
    let mut q=p.clone(); let same=q.regions[0].segments[0]; q.regions[0].segments.push(same); cases.push(q);
    let mut q=p.clone(); q.regions[0].segments=vec![mapped(100.,150.,50.,200.,50.,0.),mapped(0.,50.,50.,200.,50.,0.)]; cases.push(q);
    let mut q=p.clone(); q.regions[0].segments=vec![mapped(0.,150.,150.,200.,150.,0.),mapped(149.,200.,51.,200.,51.,0.)]; cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].projected_axial=Some(length(1e6)); cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].shear_cos=Some(scalar(1.001)); cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].axial_surface=Some(length(f64::INFINITY)); cases.push(q);
    let mut q=p.clone(); q.regions[0].segments[0].axial_surface=Some(length(1e308)); q.regions[0].segments[0].hoop_surface=Some(length(1e308)); cases.push(q);
    let mut q=p.clone(); q.regions[0].reference_area.as_mut().unwrap().value=f64::MIN_POSITIVE; cases.push(q);
    let mut q=p.clone(); q.regions[0].reference_area.as_mut().unwrap().basis=AreaBasis::WornMaterialSurface; cases.push(q);
    let mut q=p.clone(); q.regions[0].reference_area.as_mut().unwrap().value*=2.; cases.push(q);
    let mut q=p.clone(); q.regions[0].limits.as_mut().unwrap().axial_min=2.; cases.push(q);
    let mut q=p.clone(); q.regions[0].area_split=AreaSplit::ExplicitMapped {area:area(1.)}; cases.push(q);
    let mut q=p.clone(); q.material=MaterialAllocation::Assigned {source:Source::Nominal,rows:vec![]}; cases.push(q);
    let rows=vec![StrandPartition {feed:0,strand:0,regions:[RegionShare {reference_fraction:1./6.,mapped_fraction:Some(1.)};6]};2];
    let mut q=p.clone(); q.material=MaterialAllocation::Assigned {source:Source::Nominal,rows}; cases.push(q);
    let partitions=|fraction,mapped_fraction| (0..2).map(|fi| StrandPartition {feed:fi,strand:0,
        regions:[RegionShare {reference_fraction:fraction,mapped_fraction:Some(mapped_fraction)};6]}).collect();
    let mut q=p.clone(); q.material=MaterialAllocation::Assigned {source:Source::Nominal,rows:partitions(0.1,1.)}; cases.push(q);
    let mut q=p.clone(); q.material=MaterialAllocation::Assigned {source:Source::Nominal,rows:partitions(1./6.,0.5)}; cases.push(q);
    let mut rows:Vec<StrandPartition>=partitions(1./6.,1.); rows[1].strand=7;
    let mut q=p.clone(); q.material=MaterialAllocation::Assigned {source:Source::Nominal,rows}; cases.push(q);
    for (i,q) in cases.iter().enumerate() { assert!(regional_strain::evaluate(&c,q,Some(&ledger)).is_err(),"accepted {i}"); }
    let mut q=p.clone();
    q.material=MaterialAllocation::Unknown;
    q.regions[0].reference_area=None;
    for i in [1,2] { q.regions[i].reference_area=Some(Area {value:1e308,unit:AreaUnit::M2,basis:AreaBasis::RelaxedMaterial,source:Source::Nominal}); }
    assert!(regional_strain::evaluate(&c,&q,None).is_err());
    let mut bad_ledger=ledger.clone(); bad_ledger.mass.retained_g=None;
    assert!(regional_strain::evaluate(&c,&p,Some(&bad_ledger)).is_err());
    let mut json=serde_json::to_value(&p).unwrap();
    json["regions"][0]["segments"][0]["axial_surface"]["unit"]=serde_json::json!("feet");
    assert!(serde_json::from_value::<Input>(json).is_err());
    let replay:Input=serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(replay,p);
    assert_eq!(regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap(),regional_strain::evaluate(&c,&replay,Some(&ledger)).unwrap());
}

#[test]
fn full_explicit_mapped_area_is_reference_identity_but_partial_stays_unknown() {
    let c=calf300();
    let mut p=plan(&c,0,0);
    // Reproduce the review's exact dimensionless coverage/area conflict:
    // six complete regions of 10 m² each, or a falsely incomplete 5 m² each.
    // The sizes/areas deliberately are independent nominal test inputs.
    for r in &mut p.regions { r.reference_area=Some(area(10e6)); }
    let ledger=source(&p,false);
    close(ledger.area_m2,60.);
    for r in &mut p.regions {
        r.reference_area=None;
        r.area_split=AreaSplit::ExplicitMapped {area:area(5e6)};
    }
    assert!(regional_strain::evaluate(&c,&p,Some(&ledger)).is_err());
    for r in &mut p.regions { r.area_split=AreaSplit::ExplicitMapped {area:area(10e6)}; }
    let r=regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    close(r.reference_area_m2.reference,60.);
    close(r.reference_area_m2.mapped,60.);
    close(r.reference_area_m2.unresolved,0.);
    close(r.retained_g.reference,4.);
    close(r.retained_g.mapped,4.);
    for region in &r.regions {
        close(region.reference_area_m2.reference,10.);
        close(region.reference_area_m2.mapped,10.);
        close(region.reference_area_m2.unresolved,0.);
    }
    // A truly partial 220/300 reference interval with only an explicitly
    // mapped area does not establish the remaining or full area.
    let hoop=c.input().sizes[0].data.regions[2].dimensions.circumference_mm;
    p.regions[2].segments=vec![mapped(0.,220.,220.,hoop,220.,0.)];
    p.regions[2].area_split=AreaSplit::ExplicitMapped {area:area(5e6)};
    let r=regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    assert_eq!(r.regions[2].reference_area_m2.reference,None);
    close(r.regions[2].reference_area_m2.mapped,5.);
    assert_eq!(r.regions[2].reference_area_m2.unresolved,None);
    assert_eq!(r.reference_area_m2.reference,None);
    close(r.reference_area_m2.mapped,55.);
    assert_eq!(r.retained_g.mapped,None);
}

#[test]
fn consumed_source_feed_and_active_unused_quantities_must_match() {
    let c=chart();
    let p=plan(&c,0,0);
    let valid=source(&p,false);
    close(regional_strain::evaluate(&c,&p,Some(&valid)).unwrap().retained_g.reference,4.);
    let mut bad=valid.clone(); bad.feeds[0].mass.retained_g=Some(1.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    let mut bad=valid.clone(); bad.feeds[0].mass.retained_g=None;
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    let mut bad=valid.clone(); bad.feeds[0].strands[0].effective_length_m=Some(0.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    // Keep every subtotal consistent while corrupting an active strand's
    // mass: zero still cannot denote an active known amount.
    let mut bad=valid.clone(); bad.feeds[0].strands[0].mass.retained_g=Some(0.);
    bad.feeds[0].mass.retained_g=Some(0.); bad.mass.retained_g=Some(2.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    let missing=source(&p,true);
    assert_eq!(regional_strain::evaluate(&c,&p,Some(&missing)).unwrap().retained_g.reference,None);
    let mut bad=missing.clone(); bad.feeds[1].mass.retained_g=Some(0.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    let unused=source_fixture(&p,false,true);
    let report=regional_strain::evaluate(&c,&p,Some(&unused)).unwrap();
    close(report.retained_g.reference,2.); close(report.effective_length_m.reference,100.);
    for r in report.regions { close(r.material[1].effective_length_m.reference,0.); close(r.material[1].retained_g.reference,0.); }
    let mut bad=unused.clone(); bad.feeds[1].strands[0].effective_length_m=Some(0.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
    let mut bad=unused.clone(); bad.feeds[1].strands[0].mass.retained_g=Some(1.);
    bad.feeds[1].mass.retained_g=Some(1.); bad.mass.retained_g=Some(3.);
    assert!(regional_strain::evaluate(&c,&p,Some(&bad)).is_err());
}

#[test]
fn legacy_global_strain_reference_is_unmodified() {
    let recipe=Recipe::from_json(include_str!("../../../../validation/asset-v1/black.rsk.json")).unwrap();
    let before=Reference::from_recipe(&recipe).unwrap();
    let c=chart();
    let p=plan(&c,0,0);
    let ledger=source(&p,false);
    regional_strain::evaluate(&c,&p,Some(&ledger)).unwrap();
    let after=Reference::from_recipe(&recipe).unwrap();
    assert_eq!(before.metres,after.metres);
    assert_eq!(before.frequency,after.frequency);
}

#[test]
fn same_projection_across_bodies_separates_internal_gap_from_surface_area() {
    // Synthetic two-strip correspondence. Keep the same ledger and projected
    // path, varying surface dimensions independently of reference coverage.
    let chart = calf300();
    let ledger = source(&plan(&chart, 0, 0), false);
    let circumference = chart.input().sizes[0].data.regions[2].dimensions.circumference_mm;
    let total_mm2 = ledger.area_m2.unwrap() * 1e6;
    let bodies = &chart.input().body_table.data.bodies;
    assert_eq!(bodies.len(), 3);
    let mut maximum = 0_f64;
    let mut rejected = 0;
    for (bi, body) in bodies.iter().enumerate() {
        let target = body.data[2];
        let hoop = target.circumference_mm;
        let arc = target.length_mm;
        assert!(arc >= 220.);
        let mut input = plan(&chart, 0, bi);
        for width in [150., 110.] {
            let gap = 300. - 2. * width;
            input.regions[2].segments = vec![
                mapped(0., width, 110., hoop, 110., 0.),
                mapped(300. - width, 300., arc - 110., hoop, 110., 0.),
            ];
            let report = regional_strain::evaluate(&chart, &input, Some(&ledger)).unwrap();
            let calf = &report.regions[2];
            assert_eq!(calf.body, target);
            assert_eq!(calf.segments.len(), 2);
            let gaps = if gap == 0. {
                vec![]
            } else {
                vec![ReferenceInterval { start_mm: 110., end_mm: 190. }]
            };
            assert_eq!(calf.uncovered_reference, gaps);
            close(calf.reference_length_mm.reference, 300.);
            close(calf.reference_length_mm.mapped, 2. * width);
            close(calf.reference_length_mm.unresolved, gap);
            close(calf.segments[0].axial_stretch, 110. / width);
            close(calf.segments[1].axial_stretch, (arc - 110.) / width);
            close(calf.segments[0].projection_gap_mm, 0.);
            close(calf.segments[1].projection_gap_mm, arc - 220.);

            // Integrate the two local area ratios over mapped rest strips only.
            // Both allocations must recover the same synthetic surface area.
            let surface_mm2: f64 = calf.segments.iter()
                .map(|s| s.area_ratio.unwrap() * width * circumference)
                .sum();
            close(Some(surface_mm2), arc * hoop);
            let missing_mm2 = gap * circumference;
            close(calf.reference_area_m2.unresolved, missing_mm2 / 1e6);
            close(report.reference_area_m2.unresolved, missing_mm2 / 1e6);
            for (regional, whole, quantity) in [
                (calf.effective_length_m, report.effective_length_m, 150.),
                (calf.retained_g, report.retained_g, 4.),
            ] {
                let missing = quantity * missing_mm2 / total_mm2;
                close(regional.mapped, quantity * 2. * width * circumference / total_mm2);
                close(regional.unresolved, missing);
                close(whole.reference, quantity);
                close(whole.mapped, quantity - missing);
                close(whole.unresolved, missing);
                closed(regional);
                closed(whole);
            }
            assert!(report.max_relative_closure_error <= 1e-9);
            maximum = maximum.max(report.max_relative_closure_error);
        }

        // Preserve the 220 mm sum but count one mm twice. A totals-only
        // check would miss this. Then try to hide the gap with full area.
        let second = &mut input.regions[2].segments[1].reference;
        *second = ReferenceInterval { start_mm: 109., end_mm: 219. };
        let err = regional_strain::evaluate(&chart, &input, Some(&ledger)).unwrap_err();
        assert!(err.contains("overlapping"), "{err}");
        input.regions[2].segments[1].reference = ReferenceInterval { start_mm: 190., end_mm: 300. };
        input.regions[2].area_split = AreaSplit::ExplicitMapped { area: area(300. * circumference) };
        let err = regional_strain::evaluate(&chart, &input, Some(&ledger)).unwrap_err();
        assert!(err.contains("exhausts a partial reference"), "{err}");
        rejected += 2;
    }
    println!("REGIONAL_STRAIN_218 synthetic bodies=3 cases=6 max_closure={maximum:e} rejected={rejected}");
}


#[test]
fn checked_chart_matrix_keeps_partial_correspondence_and_strand_material_separate() {
    // Exercise all nine checked-in size/body identities, not the modified
    // 300 mm example. Surface and yarn observations below are deliberately
    // nominal synthetic inputs; the chart's body row alone proves no mapping.
    let chart = chart();
    let original = serde_json::to_string(&chart).unwrap();
    let c = chart.input();
    assert_eq!(c.sizes.len(), 3);
    assert_eq!(c.body_table.data.bodies.len(), 3);
    let shares = [
        [0.125, 0.125, 0.25, 0.125, 0.125, 0.25],
        [0., 0., 0.5, 0.25, 0., 0.25],
    ];
    let fractions = [
        [1., 1., 0.25, 1., 1., 0.],
        [1., 1., 0.75, 1., 1., 0.],
    ];
    let source_lengths = [100., 50.];
    let source_masses = [2., 2.];
    let to_rows = |unknown_calf: bool| (0..2).map(|fi| StrandPartition {
        feed: fi, strand: 0,
        regions: std::array::from_fn(|i| RegionShare {
            reference_fraction: shares[fi][i],
            mapped_fraction: if i == 2 && !(fi == 0 && unknown_calf) {
                Some(fractions[fi][i])
            } else {
                None // Full/empty reference coverage resolves its own split.
            },
        }),
    }).collect::<Vec<_>>();

    let mut cases = 0;
    let mut refused = 0;
    for si in 0..3 {
        // Reuse one whole reference-domain source receipt for EVERY body.
        let ledger = source(&plan(&chart, si, 0), false);
        close(ledger.mass.retained_g, 4.);
        let mut material_baseline = None;
        for bi in 0..3 {
            let mut input = plan(&chart, si, bi);
            let rest = c.sizes[si].data.regions[2].dimensions;
            let body = c.body_table.data.bodies[bi].data[2];
            let len = rest.length_mm;
            let width = len / 4.;
            let arc = body.length_mm / 4.;
            let hoop = body.circumference_mm;
            input.regions[2].segments = vec![
                mapped(0., width, arc, hoop, arc * 0.8, 0.2),
                mapped(2. * width, 3. * width, arc, hoop, arc * 0.8, -0.2),
            ];
            // Assigned reference with incomplete or degenerate observation is
            // not the same as material still awaiting a reference assignment.
            input.regions[1].segments[0].hoop_surface = None;
            input.regions[3].segments[0].shear_cos = Some(scalar(1.));
            input.regions[5].segments.clear();
            input.material = MaterialAllocation::Assigned {
                source: Source::Nominal, rows: to_rows(false),
            };
            let report = regional_strain::evaluate(&chart, &input, Some(&ledger)).unwrap();
            assert_eq!(report.material_source.as_ref(), Some(&ledger));
            let calf = &report.regions[2];
            assert_eq!(calf.rest.dimensions, rest);
            assert_eq!(calf.body, body);
            assert_eq!(calf.uncovered_reference, vec![
                ReferenceInterval { start_mm: width, end_mm: 2. * width },
                ReferenceInterval { start_mm: 3. * width, end_mm: len },
            ]);
            close(calf.reference_length_mm.mapped, len / 2.);
            close(calf.reference_length_mm.unresolved, len / 2.);
            close(calf.reference_area_m2.mapped, len * rest.circumference_mm / 2e6);
            close(calf.reference_area_m2.unresolved, len * rest.circumference_mm / 2e6);
            for seg in &calf.segments {
                assert_eq!(seg.status, MappingStatus::Complete);
                close(seg.axial_stretch, arc / width);
                close(seg.hoop_stretch, hoop / rest.circumference_mm);
                close(seg.projection_gap_mm, arc * 0.2);
                close(seg.area_ratio, arc / width * hoop / rest.circumference_mm * (0.96_f64).sqrt());
            }
            close(Some(calf.segments[0].shear_cos.unwrap()), 0.2);
            close(Some(calf.segments[1].shear_cos.unwrap()), -0.2);
            for (i, status) in [(1, MappingStatus::Missing), (3, MappingStatus::Degenerate)] {
                let region = &report.regions[i];
                assert_eq!(region.segments[0].status, status);
                assert_eq!(region.segments[0].area_ratio, None);
                close(region.reference_length_mm.unresolved, 0.);
                close(region.reference_area_m2.unresolved, 0.);
                close(region.retained_g.unresolved, 0.);
                let evidence = region.rest.dimensions.length_mm;
                close(Some(region.mapped_but_missing_surface_mm),
                    if i == 1 { evidence } else { 0. });
                close(Some(region.mapped_but_degenerate_mm),
                    if i == 3 { evidence } else { 0. });
            }
            let cuff = &report.regions[5];
            assert!(cuff.segments.is_empty());
            close(cuff.reference_length_mm.mapped, 0.);
            close(cuff.reference_length_mm.unresolved, cuff.rest.dimensions.length_mm);
            close(cuff.retained_g.mapped, 0.);
            assert_eq!(cuff.uncovered_reference, vec![
                ReferenceInterval { start_mm: 0., end_mm: cuff.rest.dimensions.length_mm },
            ]);

            // Independently evaluate each feed/strand quantity from declared
            // shares; a geometric area fraction of 1/2 is not a mass policy.
            let mut expected_length = 0.;
            let mut expected_mass = 0.;
            for i in 0..6 {
                let regional = &report.regions[i];
                assert_eq!(regional.material.len(), 2);
                for fi in 0..2 {
                    let strand = &regional.material[fi];
                    assert_eq!((strand.feed, strand.strand), (fi, 0));
                    let l = source_lengths[fi] * shares[fi][i];
                    let m = source_masses[fi] * shares[fi][i];
                    let f = fractions[fi][i];
                    close(strand.effective_length_m.reference, l);
                    close(strand.effective_length_m.mapped, l * f);
                    close(strand.effective_length_m.unresolved, l * (1. - f));
                    close(strand.retained_g.reference, m);
                    close(strand.retained_g.mapped, m * f);
                    close(strand.retained_g.unresolved, m * (1. - f));
                    closed(strand.effective_length_m);
                    closed(strand.retained_g);
                    expected_length += l * f;
                    expected_mass += m * f;
                }
                closed(regional.reference_length_mm);
                closed(regional.reference_area_m2);
                closed(regional.effective_length_m);
                closed(regional.retained_g);
            }
            // Exact independent fractions for the two deliberately nonuniform
            // yarn rows: ground 9/16 and reinforcement 5/8 mapped.
            close(Some(expected_length), 87.5);
            close(Some(expected_mass), 2.375);
            close(report.effective_length_m.reference, 150.);
            close(report.effective_length_m.mapped, expected_length);
            close(report.effective_length_m.unresolved, 150. - expected_length);
            close(report.retained_g.reference, 4.);
            close(report.retained_g.mapped, expected_mass);
            close(report.retained_g.unresolved, 4. - expected_mass);
            closed(report.reference_length_mm);
            closed(report.reference_area_m2);
            closed(report.effective_length_m);
            closed(report.retained_g);
            assert!(report.max_relative_closure_error <= 1e-9);
            let material = report.regions.iter().map(|r| (
                r.rest, r.reference_length_mm, r.reference_area_m2, r.material.clone()
            )).collect::<Vec<_>>();
            if let Some(expected) = &material_baseline {
                assert_eq!(&material, expected);
            } else {
                material_baseline = Some(material);
            }

            // Unknown nonzero assignment must not be silently turned into the
            // geometric 1/2, but the other strand and whole source remain known.
            let mut unknown = input.clone();
            unknown.material = MaterialAllocation::Assigned {
                source: Source::Nominal, rows: to_rows(true),
            };
            let report = regional_strain::evaluate(&chart, &unknown, Some(&ledger)).unwrap();
            let calf = &report.regions[2];
            close(calf.material[0].retained_g.reference, 0.5);
            assert_eq!(calf.material[0].retained_g.mapped, None);
            assert_eq!(calf.material[0].retained_g.unresolved, None);
            close(calf.material[1].retained_g.mapped, 0.75);
            close(calf.retained_g.reference, 1.5);
            assert_eq!(calf.retained_g.mapped, None);
            close(report.retained_g.reference, 4.);
            assert_eq!(report.retained_g.mapped, None);
            assert_eq!(report.retained_g.unresolved, None);

            // Preserve total mapped axial length but overlap reference
            // intervals: a sum-only conservation check would accept it.
            let mut bad = input.clone();
            bad.regions[2].segments[1].reference = ReferenceInterval {
                start_mm: width / 2., end_mm: 3. * width / 2.,
            };
            let err = regional_strain::evaluate(&chart, &bad, Some(&ledger)).unwrap_err();
            assert!(err.contains("overlapping"), "{err}");
            let mut bad = input.clone();
            if let MaterialAllocation::Assigned { rows, .. } = &mut bad.material {
                rows[0].regions[1].mapped_fraction = Some(0.5);
            }
            let err = regional_strain::evaluate(&chart, &bad, Some(&ledger)).unwrap_err();
            assert!(err.contains("contradicts empty/full"), "{err}");
            let mut bad = input.clone();
            bad.size.revision += 1;
            let err = regional_strain::evaluate(&chart, &bad, Some(&ledger)).unwrap_err();
            assert!(err.contains("stale rest size key"), "{err}");
            let mut bad = input.clone();
            bad.body.revision += 1;
            let err = regional_strain::evaluate(&chart, &bad, Some(&ledger)).unwrap_err();
            assert!(err.contains("stale body key"), "{err}");
            refused += 4;
            cases += 1;
        }
    }
    assert_eq!((cases, refused), (9, 36));
    assert_eq!(serde_json::to_string(&chart).unwrap(), original);
    println!("REGIONAL_STRAIN_218 checked_chart_cases={cases} unknown_cases={cases} refusal_cases={refused}");
}
