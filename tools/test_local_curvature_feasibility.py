import math
import unittest

from local_curvature_feasibility import (
    Frame, Rejected, chart_height, features, hull, hull_contains, patch,
    possible_intersection, robust_fit, world_patch_point,
)
from toe_gap_diagnostic import dot


class LocalCurvatureTests(unittest.TestCase):
    def test_triangle_intersection_controls(self):
        a=((0.,0.,0.),(1.,0.,0.),(0.,1.,0.))
        # Crossing, coplanar overlapping and near-contact are conservative rejects.
        crossing=((.25,.25,-1.),(.25,.25,1.),(.4,.25,.5))
        coplanar=((.1,.1,0.),(.2,.1,0.),(.1,.2,0.))
        near=tuple((x,y,z+1e-9) for x,y,z in a)
        for b in (crossing,coplanar,near):
            self.assertTrue(possible_intersection(a,b))
            self.assertTrue(possible_intersection(b,a))
        # Projected AABBs overlap but diagonally disjoint planar polytopes.
        aside=((.8,.8,0.),(1.2,.8,0.),(.8,1.2,0.))
        separated=tuple((x,y,z+.01) for x,y,z in a)
        for b in (aside,separated):
            self.assertFalse(possible_intersection(a,b))
            self.assertFalse(possible_intersection(b,a))

    def test_known_quadratic_and_condition_gate(self):
        c=(-.001,.002,.003,.004,.001,-.005)
        points=[(x/2,y/2,dot(c,features((x/2,y/2)))) for x in range(-2,3) for y in range(-2,3)]
        f,stats=robust_fit(points)
        for a,b in zip(f,c):
            self.assertAlmostEqual(a,b,places=12)
        self.assertLess(stats["vertex_residual_rms_mm"],1e-9)
        with self.assertRaisesRegex(Rejected,"ill-conditioned"):
            robust_fit([(i/20,0.,0.) for i in range(20)])
        with self.assertRaisesRegex(Rejected,"insufficient"):
            robust_fit(points[:5])

    def test_explicit_unknown_projection(self):
        a=((0.,0.,-.001),(1.,0.,-.001),(0.,1.,-.001))
        b=((1.,1.,-.001),(0.,1.,-.001),(1.,0.,-.001))
        # Shared diagonal projects to one unique depth, not two layers.
        self.assertAlmostEqual(chart_height((.5,.5),((a,True),(b,True))),-.001)
        for chart in ((),((a,False),),((a,True),(tuple((x,y,z-.001) for x,y,z in a),True))):
            with self.assertRaisesRegex(Rejected,"unknown"):
                chart_height((.2,.2),chart)

    def test_hull_support_and_fixed_edges(self):
        tri=((.10,.30,0.),(.10,.32,.02),(.10,.35,0.))
        frame=Frame.from_triangle(tri)
        corners=tuple((p[0],p[1],0.) for p in map(frame.local,tri))
        self.assertTrue(all(hull_contains(hull(corners),p) for p in corners))
        self.assertFalse(hull_contains(hull(corners),(2.,2.)))
        weights,faces,linear,curved,_=patch(corners,(-.001,0.,0.,.001,0.,.001))
        self.assertEqual(len(faces),16)
        self.assertEqual(len(weights),15)
        for w,a,b in zip(weights,linear,curved):
            if min(w)==0:
                self.assertEqual(a,b)
                self.assertEqual(world_patch_point(tri,frame,a,w),world_patch_point(tri,frame,b,w))
            if 1. in w:
                self.assertEqual(world_patch_point(tri,frame,a,w),tri[w.index(1.)])
        self.assertTrue(any(a!=b for a,b in zip(linear,curved)))
        with self.assertRaisesRegex(Rejected,"displacement exceeded"):
            patch(corners,(-.001,0.,0.,1.,0.,1.))


if __name__=="__main__":
    unittest.main()
