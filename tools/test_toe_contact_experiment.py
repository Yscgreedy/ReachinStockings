import math
import unittest
from dataclasses import replace

from toe_contact_experiment import (
    BRIDGE_SAG, CLEARANCE, CONTACT_MAX, FootFrame, Observation, certify, cross,
    dot, energy_gradient, fixture, negative_cases, peak_section, project, solve,
    sub, summaries, world_mesh,
)


class ToeContactExperimentTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.chart = fixture()
        cls.candidate, cls.receipt = solve(cls.chart)

    def test_converges_and_projected_residual_replays(self):
        c,z=self.chart,self.candidate
        self.assertEqual(self.receipt["status"],"candidate")
        self.assertLessEqual(self.receipt["projected_residual_m"],1e-9)
        e,g=energy_gradient(c,z)
        p=project(c,z,g,.137)
        self.assertLessEqual(max(abs(a-b)/.137 for a,b in zip(z,p)),1e-9)
        self.assertLess(e,self.receipt["energy_initial_m2"]*.25)
        self.assertEqual(solve(c)[0],z)

    def test_gradient_finite_difference(self):
        c=self.chart
        z=[(a+b)/2 for a,b in zip(c.baseline,c.target)]
        _,g=energy_gradient(c,z)
        eps=1e-7
        for i in (0, 93, 182, 263, 431, len(z)-1):
            plus,minus=z.copy(),z.copy()
            plus[i]+=eps
            minus[i]-=eps
            central=(energy_gradient(c,plus)[0]-energy_gradient(c,minus)[0])/(2*eps)
            self.assertAlmostEqual(central,g[i],places=9)

    def test_contact_gain_and_asymmetry(self):
        c,z=self.chart,self.candidate
        old,new=summaries(c,c.baseline),summaries(c,z)
        self.assertLess(new["contact"]["p95_forward_gap_m"],.5*old["contact"]["p95_forward_gap_m"])
        self.assertEqual(new["contact"]["near_fraction_at_2mm"],1.)
        self.assertEqual(old["contact"]["near_fraction_at_2mm"],0.)
        p=peak_section(c,z)
        self.assertLess(abs(p["longitudinal_peak_difference_m"]-.010),.002)
        self.assertLess(max(p["gap_at_a_m"],p["gap_at_b_m"]),CONTACT_MAX)
        self.assertGreater(p["registered_gap_at_trough_m"],.015)
        self.assertGreater(BRIDGE_SAG,0.)

    def test_continuous_pl_bounds_and_topology(self):
        c,z=self.chart,self.candidate
        cert=certify(c,z)
        self.assertTrue(cert["accepted"])
        self.assertGreaterEqual(cert["min_forward_clearance_m"],CLEARANCE-1e-10)
        self.assertGreaterEqual(cert["min_bridge_floor_margin_m"],-1e-10)
        self.assertEqual(cert["max_inflation_m"],0.)
        self.assertEqual(cert["fixed_boundary_error_m"],0.)
        self.assertGreater(cert["min_projected_face_area_m2"],0.)
        self.assertGreater(cert["min_oriented_uv_area"],0.)
        for tri in c.triangles:
            for bary in ((.2,.3,.5),(.67,.17,.16),(.01,.5,.49)):
                gap=sum(w*(z[i]-c.body[i]) for i,w in zip(tri,bary))
                self.assertGreaterEqual(gap,CLEARANCE-1e-10)

    def test_inflation_penetration_collapse_and_kink(self):
        cases=negative_cases(self.chart,self.candidate)
        self.assertIn("inflation",cases["inflated"]["failures"])
        self.assertIn("body_clearance",cases["penetrated"]["failures"])
        self.assertLess(cases["penetrated"]["min_forward_clearance_m"],0.)
        collapse=cases["collapsed_nonpenetrating"]
        self.assertIn("bridge_collapse",collapse["failures"])
        self.assertNotIn("body_clearance",collapse["failures"])
        self.assertLess(collapse["min_bridge_floor_margin_m"],-.010)
        kink=cases["bounded_but_kinked"]
        self.assertEqual(kink["failures"],["second_difference_budget"])
        self.assertTrue(all(not result["accepted"] for result in cases.values()))

    def test_mutations_boundary_uv_and_faces(self):
        c,z=self.chart,self.candidate
        changed=list(z); changed[0]+=.00001
        self.assertIn("fixed_boundary_moved",certify(c,changed)["failures"])
        broken_uv=tuple((0.,0.) for _ in c.uv)
        self.assertIn("chart_topology_or_uv_changed",certify(c,z,uv=broken_uv)["failures"])
        badtri=(tuple(reversed(c.triangles[0])),)+c.triangles[1:]
        self.assertIn("chart_topology_or_uv_changed",certify(c,z,triangles=badtri)["failures"])
        badtri=((0,0,0),)+c.triangles[1:]
        self.assertFalse(certify(c,z,triangles=badtri)["accepted"])
        self.assertFalse(certify(c,z[:-1])["accepted"])

    def test_budget_failure_returns_original(self):
        c=self.chart
        z,result=solve(c,max_iters=1)
        self.assertEqual(z,c.baseline)
        self.assertEqual(result["status"],"fallback_iteration_budget")

    def test_unreliable_observation_gate(self):
        # Exact forward axis/status from #117 generic CC0 example output,
        # used ONLY to drive a fallback gate, not to fit CC0 geometry.
        f=(-.06884989999955037,0.,.9976270301420526)
        generic=Observation(frame=FootFrame(lateral=cross((0.,1.,0.),f),forward=f),
                            fallback="UnsupportedDistalTransition",confidence=0.,
                            transition_m=None,peak_count=0)
        for obs in (generic,Observation(confidence=0.),Observation(peak_count=1),
                    Observation(transition_m=None),Observation(confidence=math.nan),
                    Observation(transition_m=(.12,.11)),Observation(closed_toe=False)):
            c=fixture(obs)
            z,r=solve(c)
            self.assertEqual(r["status"],"fallback_unreliable_observation")
            self.assertEqual(z,c.baseline)

    def test_known_rotation_and_mirrored_frame(self):
        # Exact standard CC0 forward direction from #117; no CC0 fitting.
        f=(-.09962591053384617,0.,.9950249634809681)
        lateral=cross((0.,1.,0.),f)
        frame=FootFrame(ankle_band_center_m=(.11,.08,-.03),lateral=lateral,forward=f)
        left=fixture(Observation(frame=frame))
        z,r=solve(left)
        self.assertEqual(z,self.candidate)
        self.assertEqual(r["status"],"candidate")
        for pos,(x,y),s in zip(world_mesh(left,z),left.xy,z):
            delta=sub(pos,frame.ankle_band_center_m)
            self.assertAlmostEqual(dot(delta,lateral),x,places=12)
            self.assertAlmostEqual(dot(delta,frame.up),y,places=12)
            self.assertAlmostEqual(dot(delta,f),s,places=12)
        right_frame=replace(frame,lateral=tuple(-v for v in lateral))
        right=fixture(Observation(frame=right_frame))
        self.assertEqual(solve(right)[0],z)
        self.assertGreater(certify(right,z)["min_projected_face_area_m2"],0.)
        self.assertGreater(certify(right,z)["min_oriented_uv_area"],0.)
        # Arbitrary rigid tilt (not just yaw).
        angle=.62
        ct,st=math.cos(angle),math.sin(angle)
        def tilt(v): return (v[0],ct*v[1]-st*v[2],st*v[1]+ct*v[2])
        tilt_frame=FootFrame((-.3,.4,.2),tilt(lateral),tilt(frame.up),tilt(f))
        tilted=fixture(Observation(frame=tilt_frame))
        self.assertEqual(solve(tilted)[0],z)
        self.assertTrue(certify(tilted,z)["accepted"])

    def test_invalid_frame_rejects_before_fit(self):
        for f in (FootFrame(forward=(0.,1.,0.)),FootFrame(lateral=(2.,0.,0.)),
                  FootFrame(up=(0.,math.nan,0.))):
            with self.assertRaises(ValueError):
                fixture(Observation(frame=f))


if __name__=="__main__":
    unittest.main()
