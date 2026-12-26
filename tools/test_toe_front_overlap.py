import math
import unittest

from toe_front_overlap import SIGN_EPS, Frame, compare, intersect, area, patch, select, observe
from toe_gap_diagnostic import Mesh


def patches(points,tris,hand=1):
    out=[]
    for i,ids in enumerate(tris):
        tri=tuple(points[k] for k in ids)
        p=patch(i,tri,tri,hand)
        if p is not None: out.append(p)
    return out


SQUARE=((0.,0.,0.),(.04,0.,0.),(.04,.04,0.),(0.,.04,0.))
DIAG_AC=((0,1,2),(0,2,3))
DIAG_BD=((0,1,3),(1,2,3))


class FrontOverlapTest(unittest.TestCase):
    def test_nonmatching_interior_penetration(self):
        body=tuple((x,y,.01 if i in (0,2) else 0.) for i,(x,y,_) in enumerate(SQUARE))
        stocking=tuple((x,y,z+.001) for x,y,z in body)
        # Every corresponding source vertex is outside by +1 mm, but
        # the diagonal-crossing interior is inside by -9 mm.
        result=compare(patches(body,DIAG_AC),patches(stocking,DIAG_BD))
        self.assertEqual(result["matched_pairs"],4)
        self.assertAlmostEqual(result["matched_projected_area_m2"],.0016,places=12)
        self.assertAlmostEqual(result["min_registered_forward_gap_m"],-.009,places=12)
        self.assertAlmostEqual(result["max_registered_forward_gap_m"],.001,places=12)
        self.assertGreater(result["negative_projected_area_m2"],0.)
        self.assertEqual(result["minimum_witness"]["local_xy_m"],(.02,.02))

    def test_equal_offset_and_nonmatching_topology(self):
        z=tuple((x,y,.003) for x,y,_ in SQUARE)
        result=compare(patches(SQUARE,DIAG_AC),patches(z,DIAG_BD))
        self.assertAlmostEqual(result["min_registered_forward_gap_m"],.003,places=12)
        self.assertAlmostEqual(result["max_registered_forward_gap_m"],.003,places=12)
        self.assertAlmostEqual(result["matched_projected_area_m2"],.0016,places=12)
        self.assertEqual(result["negative_projected_area_m2"],0.)
        self.assertEqual(result["body"]["ambiguous_patches"],0)
        self.assertEqual(result["stocking"]["ambiguous_patches"],0)

    def test_two_front_layers_poison_whole_facets(self):
        doubled=SQUARE+tuple((x,y,.005) for x,y,_ in SQUARE)
        b=patches(doubled,DIAG_AC+tuple(tuple(i+4 for i in t) for t in DIAG_BD))
        result=compare(b,patches(SQUARE,DIAG_AC))
        self.assertEqual(result["body"]["ambiguous_patches"],4)
        self.assertEqual(result["status"],"unknown_no_unique_overlap")
        self.assertIsNone(result["min_registered_forward_gap_m"])
        self.assertEqual(result["matched_projected_area_m2"],0.)

    def test_uncovered_partial_overlap(self):
        shifted=tuple((x+.02,y,.001) for x,y,_ in SQUARE)
        r=compare(patches(SQUARE,DIAG_AC),patches(shifted,DIAG_BD))
        self.assertAlmostEqual(r["matched_projected_area_m2"],.0008,places=12)
        self.assertAlmostEqual(r["body"]["matched_fraction_of_summed_front_area"],.5,places=12)
        self.assertAlmostEqual(r["body"]["unmatched_unambiguous_projected_area_m2"],.0008,places=12)
        self.assertEqual(r["status"],"partial_registered_overlap")

    def test_edge_only_and_degenerate_excluded(self):
        shifted=tuple((x+.04,y,.002) for x,y,_ in SQUARE)
        r=compare(patches(SQUARE,DIAG_AC),patches(shifted,DIAG_BD))
        self.assertIsNone(r["min_registered_forward_gap_m"])
        self.assertEqual(r["matched_pairs"],0)
        self.assertFalse(patches(((0.,0.,0.),(.04,0.,0.),(.04,0.,.04)),((0,1,2),)))

    def test_mirror_front_winding(self):
        points=tuple((-x,y,z) for x,y,z in SQUARE)
        r=compare(patches(points,DIAG_AC,-1),patches(tuple((x,y,z+.002) for x,y,z in points),DIAG_BD,-1))
        self.assertAlmostEqual(r["min_registered_forward_gap_m"],.002,places=12)
        self.assertAlmostEqual(r["matched_projected_area_m2"],.0016,places=12)
        self.assertFalse(patches(points,DIAG_AC,1))

    def test_known_area_negative_and_sign_tolerance(self):
        r=compare(patches(SQUARE,DIAG_AC),patches(tuple((x,y,-.001) for x,y,_ in SQUARE),DIAG_BD))
        self.assertAlmostEqual(r["negative_projected_area_m2"],.0016,places=12)
        r=compare(patches(SQUARE,DIAG_AC),patches(SQUARE,DIAG_BD))
        self.assertAlmostEqual(r["within_sign_tolerance_area_m2"],.0016,places=12)
        self.assertEqual(r["negative_projected_area_m2"],0.)

    def test_exact_negative_sign_boundary_not_double_counted(self):
        for gap in (-SIGN_EPS, SIGN_EPS):
            plane=tuple((x,y,gap) for x,y,_ in SQUARE)
            r=compare(patches(SQUARE,DIAG_AC),patches(plane,DIAG_BD))
            self.assertEqual(r["min_registered_forward_gap_m"],gap)
            self.assertEqual(r["negative_projected_area_m2"],0.)
            self.assertAlmostEqual(r["within_sign_tolerance_area_m2"],r["matched_projected_area_m2"],places=12)

    def test_section_clipping_and_fallback(self):
        # World x belongs to explicitly selected left side. Front plane slopes
        # from 0 to 4 cm along x, clip at s=2 cm: half projected area remains.
        points=tuple((x+.1,y,x) for x,y,_ in SQUARE)
        m=Mesh(points,DIAG_AC)
        f=Frame((.1,0.,0.),(1.,0.,0.),(0.,1.,0.),(0.,0.,1.),.02)
        p,_=select(m,f,1,.1)
        self.assertAlmostEqual(sum(area(v.poly) for v in p),.0008,places=12)
        meta={"units":"m","height_ceiling_m":.1,
              "left":{"fallback":"UnsupportedDistalTransition","confidence":0,"peaks":0},
              "right":{"fallback":"MissingSide","confidence":0,"peaks":0}}
        self.assertEqual(observe(m,m,meta)["left"]["status"],"unknown_unreliable_observation")

    def test_frame_validation(self):
        f={"fallback":None,"confidence":.8,"peaks":2,"origin_m":[0.,0.,0.],
           "lateral":[1.,0.,0.],"up":[0.,1.,0.],"forward":[0.,0.,1.],
           "transition_m":[.01,.03],"section_s_m":.02}
        self.assertIsNotNone(Frame.read(f))
        with self.assertRaises(ValueError):
            Frame.read({**f,"forward":[1.,0.,0.]})
        with self.assertRaises(ValueError):
            Frame.read({**f,"section_s_m":math.nan})
        with self.assertRaises(ValueError):
            Frame.read({**f,"section_s_m":.05})


if __name__=="__main__":
    unittest.main()
