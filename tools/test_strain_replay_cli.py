"""Exercise replay argument and path guards with deliberately incomplete receipts."""

import hashlib
from pathlib import Path
import runpy
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


class ReplayCliTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / "evidence"
        self.folder.mkdir()
        self.output = self.folder.parent / "faces.json"

    def invoke(self, output, version=2):
        script = Path(__file__).with_name("replay_blender53_full_leg_strain.py")
        data = ('{"schema":"reachin-blender-full-leg-strain.v%d","closure_protocol":{}}' % version).encode()
        (self.folder / "full_leg_strain_receipt.json").write_bytes(data)
        argv = [str(script), "--", "--evidence", str(self.folder),
                "--receipt-sha256", hashlib.sha256(data).hexdigest(), "--face-report", str(output)]
        # Only the version check and import bindings are available. No host readback.
        imports = {"bpy": SimpleNamespace(app=SimpleNamespace(version=(5, 3))),
                   "render_optical_coupon_blender": SimpleNamespace(exr_channels=None)}
        with patch.dict(sys.modules, imports), patch.object(sys, "argv", argv), patch.object(sys, "path", sys.path.copy()):
            runpy.run_path(str(script), run_name="__main__")

    def test_refuse_inside_evidence_and_existing_destination(self):
        inside = self.folder / "faces.json"
        with self.assertRaisesRegex(ValueError, "outside evidence"):
            self.invoke(inside)
        self.assertFalse(inside.exists())
        self.output.write_bytes(b"keep")
        with self.assertRaisesRegex(ValueError, "already exists"):
            self.invoke(self.output)
        self.assertEqual(self.output.read_bytes(), b"keep")

    def test_new_external_path_still_requires_verified_v2(self):
        with self.assertRaisesRegex(ValueError, "requires v2"):
            self.invoke(self.output, version=1)
        with self.assertRaisesRegex(ValueError, "unexpected closure protocol"):
            self.invoke(self.output)
        self.assertFalse(self.output.exists())
