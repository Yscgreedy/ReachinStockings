"""Reproducible positive and negative controls for #114A's authored fixture."""
from dataclasses import replace
import math
import unittest

from render_binding_experiment import (
    DT, SEAM_IDS, SOURCE, Rejected, add, affine_error, bind, digest, dot, frame_geometry,
    lbs_counterexample, mix, mul, normal_error, norm, physical_key, poses, rigid_pose,
    rotate, run, sub, transfer,
)


class RenderBindingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.states = poses()
        cls.report = run()

    def test_same_coarse_state_and_dyadic_samples_across_precision(self):
        before=digest(self.states)
        self.assertEqual(self.report["coarse_state_sha256"],before)
        self.assertEqual(self.report["physical_triangles"],2)
        for i,p in enumerate(self.states):
            self.assertEqual(p.time_s,i*DT)
        for level in (1,4,16):
            r=self.report["render_precision"][str(level)]
            self.assertEqual(r["triangles"],2*level)
            self.assertLess(r["matched_previous_precision_max_error_m"],1e-12)
            self.assertLess(r["affine_tracking_max_error_m"],1e-12)
            self.assertLess(r["seam_max_error_m"],1e-12)
            self.assertLess(r["nominal_scalar_transfer_max_error"],1e-12)
            self.assertLess(r["normal_offset_component_max_error_m"],1e-12)
            self.assertGreaterEqual(r["min_signed_offset_from_parent_plane_m"],-1e-12)
        self.assertEqual(digest(self.states),before)

    def test_rigid_transform_and_nonrigid_local_offset(self):
        plan=bind(4)
        rest=transfer(plan,self.states[0])
        moved=transfer(plan,rigid_pose(self.states[0]))
        for a,b in zip(rest.positions,moved.positions):
            self.assertLess(norm(sub(add(rotate(a),(.3,-.4,.2)),b)),1e-12)
        final=self.states[-1]
        detailed=transfer(plan,final)
        plain=transfer(bind(4,False),final)
        for binding,p,q,n in zip(plan.bindings,detailed.positions,plain.positions,detailed.coarse_normals):
            a,b,c=(final.positions[i] for i in SOURCE[binding.source_triangle])
            w=tuple(x/plan.denominator for x in binding.numerators)
            self.assertLess(norm(sub(q,mix((a,b,c),w))),1e-12)
            wanted=add(add(mul(sub(b,a),binding.tangent_coefficients[0]),
                           mul(sub(c,a),binding.tangent_coefficients[1])),
                       mul(n,binding.normal_offset_m))
            self.assertLess(norm(sub(sub(p,q),wanted)),1e-12)
        self.assertGreater(self.report["render_precision"]["16"]["local_detail_max_displacement_m"],.001)

    def test_normals_are_recomputed_not_copied(self):
        affine=bind(4,False)
        detailed=bind(4)
        for pose in self.states:
            self.assertLess(normal_error(affine,transfer(affine,pose)),3e-6)
            self.assertGreater(normal_error(detailed,transfer(detailed,pose)),1.)

    def test_seam_charts_and_shared_endpoint_mapping(self):
        plan=bind(4)
        seam={}
        for i,b in enumerate(plan.bindings):
            key=physical_key(b)
            if set(index for index,_ in key)<=SEAM_IDS:
                seam.setdefault(key,[]).append(i)
        self.assertEqual(len(seam),5)
        for a,b in seam.values():
            self.assertNotEqual(plan.uv[a],plan.uv[b])
            for p in (self.states[0],self.states[-1]):
                r=transfer(plan,p)
                self.assertLess(norm(sub(r.positions[a],r.positions[b])),1e-12)
        self.assertEqual(plan,bind(4))

    def test_incompatible_normal_offset_at_hinge_rejected(self):
        plan=bind(4)
        mutated=tuple(replace(b,normal_offset_m=.001) if set(i for i,_ in physical_key(b))<=SEAM_IDS else b
                      for b in plan.bindings)
        broken=replace(plan,bindings=mutated)
        self.assertLess(transfer(broken,self.states[0]).seam_error_m,1e-12)
        self.assertGreater(self.report["incompatible_1mm_seam_normal_offset_hinge_gap_m"],.0005)
        with self.assertRaisesRegex(Rejected,"incompatible seam"):
            transfer(broken,self.states[-1])

    def test_changed_topology_degenerate_pose_and_missing_reference(self):
        plan=bind(4)
        p=self.states[-1]
        with self.assertRaisesRegex(Rejected,"topology"):
            transfer(plan,replace(p,triangles=tuple(reversed(p.triangles))))
        with self.assertRaisesRegex(Rejected,"degenerate"):
            transfer(plan,replace(p,positions=(p.positions[1],*p.positions[1:])))
        with self.assertRaisesRegex(Rejected,"missing reference"):
            transfer(replace(plan,bindings=plan.bindings[:-1]),p)
        with self.assertRaisesRegex(Rejected,"connectivity"):
            transfer(replace(plan,triangles=((0,1,1),)+plan.triangles[1:]),p)

    def test_invalid_reference_uv_and_offset(self):
        plan=bind(4)
        p=self.states[-1]
        for bad in (replace(plan.bindings[0],source_triangle=99),
                    replace(plan.bindings[0],numerators=(5,0,0)),
                    replace(plan.bindings[0],normal_offset_m=math.nan),
                    replace(plan.bindings[0],normal_offset_m=-.0001),
                    replace(plan.bindings[0],tangent_coefficients=(.5,0.))):
            with self.assertRaisesRegex(Rejected,"invalid source face"):
                transfer(replace(plan,bindings=(bad,)+plan.bindings[1:]),p)
        with self.assertRaisesRegex(Rejected,"exits source triangle"):
            outside=replace(plan.bindings[0],tangent_coefficients=(-.01,0.))
            transfer(replace(plan,bindings=(outside,)+plan.bindings[1:]),p)
        with self.assertRaisesRegex(Rejected,"UV reference changed"):
            transfer(replace(plan,uv=((99.,99.),)+plan.uv[1:]),p)
        with self.assertRaisesRegex(Rejected,"unsupported"):
            bind(8)

    def test_interpolated_skin_is_not_barycentric_motion(self):
        r=lbs_counterexample()
        self.assertEqual(r["barycentric_m"],(0.,.05,0.))
        self.assertEqual(r["interpolated_skin_m"],(.025,.025,0.))
        self.assertAlmostEqual(r["discrepancy_m"],math.sqrt(2)*.025)


if __name__=="__main__":
    unittest.main()
