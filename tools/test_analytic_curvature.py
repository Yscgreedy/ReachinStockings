"""Analytic truth, protected domains and deliberate rejection cases for #110A."""
import math
import unittest

from analytic_curvature import (
    Mesh, Reference, Rejected, boundary_loops, experiment, fixture, norm,
    refine, surface_certificate, topology, triangle_radius_range,
)


class AnalyticCurvatureTests(unittest.TestCase):
    def test_sphere_improves_actual_surface_at_equal_face_count(self):
        result = experiment("sphere")["metrics"]
        a, b, c = (result[n] for n in ("original", "linear", "curved"))
        self.assertEqual(16*a["triangles"], b["triangles"])
        self.assertEqual(b["triangles"], c["triangles"])
        self.assertEqual(b["vertices"], c["vertices"])
        self.assertAlmostEqual(a["forward_distance_bound_m"], b["forward_distance_bound_m"], places=12)
        self.assertLess(c["forward_distance_bound_m"], 0.10*b["forward_distance_bound_m"])
        self.assertLess(c["reverse_registered_max_m"], 0.10*b["reverse_registered_max_m"])
        self.assertLess(c["normal_angle_bound_deg"], 0.30*b["normal_angle_bound_deg"])
        self.assertGreaterEqual(c["clearance_min_m"], 0.001)
        self.assertLessEqual(c["clearance_max_m"], 0.003+1e-12)

    def test_fixed_cylinder_boundary_preserves_worst_error_honestly(self):
        result = experiment("cylinder")["metrics"]
        a, b, c = (result[n] for n in ("original", "linear", "curved"))
        self.assertEqual(16*a["triangles"], c["triangles"])
        self.assertEqual(b["triangles"], c["triangles"])
        self.assertEqual(b["boundary_loops"], c["boundary_loops"])
        self.assertAlmostEqual(a["forward_distance_bound_m"], c["forward_distance_bound_m"], places=12)
        self.assertLess(c["sample_area_weighted_rms_m"], 0.35*b["sample_area_weighted_rms_m"])
        self.assertLess(c["sample_normal_rms_deg"], 0.50*b["sample_normal_rms_deg"])
        self.assertLess(c["reverse_registered_rms_m"], 0.30*b["reverse_registered_rms_m"])
        # Boundaries can worsen the worst normal even when RMS improves.
        self.assertGreater(c["normal_angle_bound_deg"], b["normal_angle_bound_deg"])

    def test_shared_edges_fixed_rings_protected_faces_and_determinism(self):
        ref = Reference("cylinder",0.05,0.003,0.001,0.003,0.12)
        source = fixture(ref)
        out = refine(source,ref,2,frozenset({17,18}))
        self.assertEqual(out, refine(source,ref,2,frozenset({17,18})))
        self.assertEqual(source.vertices, out.curved.vertices[:len(source.vertices)])
        self.assertEqual(out.linear.faces, out.curved.faces)
        self.assertEqual(tuple([i for i in range(len(source.faces)) for _ in range(16)]),out.owners)
        loops = boundary_loops(topology(out.curved))
        self.assertEqual([64,64], sorted(map(len,loops)))
        ring_vertices = {v for loop in loops for v in loop}
        protected_vertices = {
            v for f,owner in zip(out.curved.faces,out.owners) if owner in {17,18} for v in f
        }
        self.assertTrue(ring_vertices | protected_vertices <= out.fixed_vertices)
        for i in out.fixed_vertices:
            self.assertEqual(out.linear.vertices[i],out.curved.vertices[i])
        self.assertTrue(any(a != b for a,b in zip(out.linear.vertices,out.curved.vertices)))
        self.assertTrue(all(abs(norm(ref.radial(out.curved.vertices[i]))-ref.target) < 1e-12
                            for i in range(len(out.curved.vertices)) if i not in out.fixed_vertices))
        # No seam duplication: total vertices of annulus and face-to-edge adjacency.
        self.assertEqual(len(out.curved.vertices), len(set(out.curved.vertices)))
        self.assertEqual(576,len(out.curved.vertices))

    def test_fourfold_lattice(self):
        ref=Reference("sphere",0.05,0.006,0.001,0.006)
        source=fixture(ref)
        out=refine(source,ref,1)
        self.assertEqual(len(source.faces)*4,len(out.curved.faces))
        self.assertEqual(len(source.vertices)+len(topology(source)),len(out.curved.vertices))
        self.assertAlmostEqual(sum(1 for i in out.owners if i==0),4)

    def test_radial_min_checks_triangle_interior_not_just_vertices(self):
        root3=math.sqrt(3)/2
        a,b,c=(1.,0.,0.),(-.5,root3,0.),(-.5,-root3,0.)
        low,high=triangle_radius_range(a,b,c)
        self.assertAlmostEqual(low,0.,places=14)
        self.assertAlmostEqual(high,1.,places=14)
        a,b,c=(1.,0.,.2),(-.5,root3,.2),(-.5,-root3,.2)
        low,high=triangle_radius_range(a,b,c)
        self.assertAlmostEqual(low,.2,places=14)
        self.assertAlmostEqual(high,math.sqrt(1.04),places=14)

    def test_positive_vertex_clearance_does_not_allow_interior_penetration(self):
        ref=Reference("sphere",0.05,0.0001,0.00005,0.0001)
        source=fixture(ref)
        self.assertTrue(all(norm(p)>ref.radius for p in source.vertices))
        with self.assertRaisesRegex(Rejected,"triangle interior"):
            refine(source,ref,1)

    def test_fixed_boundary_is_not_moved_to_hide_failed_clearance(self):
        ref=Reference("cylinder",0.05,0.003,0.0025,0.003,0.12)
        with self.assertRaisesRegex(Rejected,"triangle interior"):
            refine(fixture(ref),ref,2)

    def test_invalid_or_open_sphere_and_nonmanifold_triangles_reject(self):
        ref=Reference("sphere",0.05,0.003,0.001,0.003)
        source=fixture(ref)
        f=source.faces[0]
        for faces in (
            source.faces+(f,),
            source.faces+((f[0],f[1],source.faces[8][2]),),
            source.faces[1:],
            ((f[0],f[2],f[1]),)+source.faces[1:],
        ):
            with self.subTest(count=len(faces)):
                with self.assertRaises(Rejected):
                    refine(Mesh(source.vertices,faces),ref,2)

    def test_unsupported_reference_and_out_of_region_reject(self):
        with self.assertRaisesRegex(Rejected,"unsupported analytic domain"):
            Reference("unknown-body-or-toe-bridge",0.05,0.003,0.001,0.003)
        ref=Reference("sphere",0.05,0.003,0.001,0.003)
        source=fixture(ref)
        p=source.vertices[0]
        shifted=Mesh(((p[0],p[1],p[2]+0.00001),)+source.vertices[1:],source.faces)
        with self.assertRaisesRegex(Rejected,"source is not on"):
            refine(shifted,ref,2)
        with self.assertRaisesRegex(Rejected,"unsupported level"):
            refine(source,ref,9)
        with self.assertRaisesRegex(Rejected,"protected face"):
            refine(source,ref,2,{len(source.faces)})


if __name__ == "__main__":
    unittest.main()
