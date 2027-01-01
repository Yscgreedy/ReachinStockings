"""Portable handoff checks. These tests never launch Blender or assert host acceptance."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import full_leg_v2 as gate


class HandoffTests(unittest.TestCase):
    def test_exact_marker(self):
        line = 'PASS {"receipt_sha256":"example"}\n'
        self.assertEqual(gate.marker("OTHER " + line + line, "PASS"), {"receipt_sha256": "example"})
        for log in ("OTHER " + line, line * 2):
            with self.assertRaisesRegex(ValueError, "expected one"):
                gate.marker(log, "PASS")

    def test_changed_receipt_stops_before_replay(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "examples").mkdir()
            (root / "examples/blender_native_stockings").touch()
            (root / "libreachin_ffi.so").touch()

            def changed(script, args, log, name):
                self.assertEqual(script, gate.CAPTURE)
                args[1].mkdir()
                (args[1] / "full_leg_strain_receipt.json").write_text("{}")
                return {"receipt_sha256": "0" * 64}

            with patch.object(gate, "host", side_effect=changed) as host:
                with self.assertRaisesRegex(ValueError, "receipt differs"):
                    gate.run(root, root / "out")
                host.assert_called_once()

    def test_face_accounting(self):
        receipt = {"camera_views": {}}
        report = dict(schema="reachin-strain-face-response.v1", receipt_sha256="pin",
                      seeds=[251021, 251022], states=["legacy", "refreshed"], cohorts=[])
        for region in ("thigh", "knee", "calf", "ankle", "instep"):
            camera = "instep" if region == "instep" else "whole_leg"
            rows = receipt["camera_views"].setdefault(camera, {"regions": []})["regions"]
            for band in ("front", "middle", "rim"):
                rows.append(dict(region=region, view=band, pixels=20))
                report["cohorts"].append(dict(camera=camera, region=region, band=band, usable_pixels=20,
                                              faces=[dict(source_face=2, pixels=18)], fallback_excluded=2,
                                              status="observed"))
        first = report["cohorts"][0]
        first.update(faces=[], fallback_excluded=20, status="unobservable")
        gate.check_faces(report, receipt, "pin", 3)
        for change in (dict(status="observed"), dict(fallback_excluded=19), dict(camera="instep"),
                       dict(faces=[dict(source_face=3, pixels=18)], fallback_excluded=2, status="observed")):
            with self.subTest(change=change), patch.dict(first, change), self.assertRaises(ValueError):
                gate.check_faces(report, receipt, "pin", 3)
        with self.assertRaisesRegex(ValueError, "match capture"):
            gate.check_faces(report, receipt, "other", 3)
