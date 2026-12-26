"""Independent controls for the #140 audit motion cap and example precision."""
import json
import math
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from contact_surface_audit import CONTACT_TRUST_M, audit, checked_motion, position_from_example
import local_curvature_feasibility as qa


def row(a, b):
    return [((1., 0., 0.), a, b)]


class ContactSurfaceAuditTests(unittest.TestCase):
    def test_strict_production_limit_not_historical_quadratic_limit(self):
        self.assertEqual(CONTACT_TRUST_M, .00049)
        a = (0., 0., 0.)
        # A positive step exactly on the cap is allowed.
        self.assertEqual(checked_motion(row(a, (.00049, 0., 0.))), .00049)
        # The previous 1.5 mm experimental bound would accept these.
        for move in (math.nextafter(.00049, math.inf), .00050, .001):
            with self.subTest(move=move):
                with self.assertRaisesRegex(ValueError, "excessive motion"):
                    checked_motion(row(a, (move, 0., 0.)))
        # Enforce the 3D displacement, not each independent component.
        with self.assertRaisesRegex(ValueError, "excessive motion"):
            checked_motion(row(a, (.00035, .00035, 0.)))

    def test_reject_unchanged_or_nonfinite_motion(self):
        a = (0., 0., 0.)
        for b in (a, (math.nan, 0., 0.), (math.inf, 0., 0.)):
            with self.subTest(b=b):
                with self.assertRaises(ValueError):
                    checked_motion(row(a, b))
        with self.assertRaisesRegex(ValueError, "invalid patch motion"):
            checked_motion([])

    def test_audit_entry_rejects_over_cap_before_other_checks(self):
        # Minimal authored fixture, not a real body fit. Only the region
        # selection is substituted; the actual audit gate must reject the
        # complete dyadic patch before any body-fit/clearance claims.
        tri = ((.10, .30, 0.), (.10, .33, 0.), (.10, .30, .03))
        weights, faces = qa.fixture_grid()
        rows = []
        for face in faces:
            for i in face:
                w = weights[i]
                a = qa.blend(tri, w)
                b = a if min(w) == 0 else qa.add(a, (.0005, 0., 0.))
                rows.append((w, a, b))
        with tempfile.TemporaryDirectory() as root:
            directory = Path(root) / "standard"
            directory.mkdir()
            files = {
                "stocking-lod0.obj": b"""v .10 .30 0
v .10 .33 0
v .10 .30 .03
f 1 2 3
""",
                "body.obj": b"""v .0986 .30 0
v .0986 .33 0
v .0986 .30 .03
f 1 2 3
""",
                "frames.json": b"{}",
                "recipe.rsk.json": b"{}",
            }
            for filename, contents in files.items():
                (directory / filename).write_bytes(contents)
            (directory / "snapshot.json").write_text(json.dumps({
                "fixture": "standard", "topology_matches": True,
                "hashes": {name: qa.sha(data) for name, data in files.items()},
            }))
            with patch("contact_surface_audit.qa.eligible_faces", return_value=[(0, .32)]):
                with self.assertRaisesRegex(ValueError, "unchanged or excessive motion"):
                    audit(directory, {("standard", 0): rows})

    def test_restore_f32_before_checking_round_trip_decimal(self):
        # Rust f32 Display emits shortest round-trip strings.
        # Parsing these as f64 directly would falsely pass the 0.49 mm cap.
        before = ("0.5", "0", "0")
        after = ("0.50049", "0", "0")
        self.assertLessEqual(float(after[0]) - float(before[0]), CONTACT_TRUST_M)
        a = position_from_example(before)
        b = position_from_example(after)
        self.assertGreater(b[0] - a[0], CONTACT_TRUST_M)
        with self.assertRaisesRegex(ValueError, "excessive motion"):
            checked_motion(row(a, b))
        # A genuine representable step below the cap still passes.
        c = position_from_example(("0.50048", "0", "0"))
        self.assertGreater(checked_motion(row(a, c)), 0.)
        for tokens in (("nan", "0", "0"), ("inf", "0", "0"), ("0", "0")):
            with self.assertRaises(ValueError):
                position_from_example(tokens)


if __name__ == "__main__":
    unittest.main()
