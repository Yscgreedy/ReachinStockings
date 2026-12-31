"""Host-independent controls for the mixed OBJ readback oracle."""
import unittest

from check_mixed_obj import SOURCE, verify


def patch(ids, triangles):
    return {i: (i, *SOURCE[i]) for i in ids}, triangles


def sample():
    return [
        patch((2, 3, 0, 1), [(1, 2, 0), (3, 0, 2)]),
        patch((1, 2, 0), [(2, 0, 1)]),
        patch((5, 7, 4), [(4, 5, 7)]),
        patch((6, 7, 5), [(5, 6, 7)]),
        patch((0, 3, 8), [(0, 3, 8)]),
    ]


class MixedObj(unittest.TestCase):
    def test_cyclic_order_and_both_host_diagonals(self):
        rows = sample()
        self.assertEqual(verify(rows[::-1]), "AC")
        rows[0][1][:] = [(3, 0, 1), (3, 1, 2)]
        self.assertEqual(verify(rows), "BD")

    def test_reject_changed_authored_split_and_multiplicity(self):
        rows = sample()
        for replacement in ([], [rows[4]], [rows[1], rows[1]],
                            [patch((0, 2, 1), [(0, 2, 1)])]):
            with self.assertRaises(ValueError):
                verify(rows[:1] + replacement + rows[2:])
        rows[2:4] = [patch(ids, [ids]) for ids in ((4, 5, 6), (4, 6, 7))]
        with self.assertRaises(ValueError):
            verify(rows)

    def test_reject_reversed_degenerate_duplicate_or_foreign_loops(self):
        rows = sample()
        for bad in ((2, 1, 0), (0, 0, 2), (0, 2, 3), (0, 1, 8)):
            rows[0][1][0] = bad
            with self.assertRaises(ValueError):
                verify(rows)

    def test_reject_welded_seam_and_damaged_corners(self):
        rows = sample()
        p, uv, n = SOURCE[4]
        for bad in ((0, p, uv, n), (4, p, SOURCE[0][1], n), (4, p, uv, (0, 0, -1)),
                    (4, (float("nan"), 0, 0), uv, n), (4, (0, 0, 0), uv, n)):
            rows[2][0][4] = bad
            with self.assertRaises(ValueError):
                verify(rows)
