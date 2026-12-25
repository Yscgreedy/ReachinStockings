"""Native check for a PlainSheer package with an averaged macro texture.

blender -b --python-exit-code 1 --python tools/test_blender_micro_normal.py -- PACKAGE
"""
import json
import math
import runpy
import sys
from pathlib import Path

import bpy


def main():
    package = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
    manifest = json.loads((package / "manifest.json").read_text(encoding="utf-8"))
    stitches = manifest["strain"]["stitches_per_uv"]
    assert manifest["weave_type"] == "plain_sheer_nylon"
    assert max(stitches) >= manifest["macro_resolution"]
    assert manifest["normal_convention"] in ("open_g_l", "direct_x")

    bpy.ops.wm.read_factory_settings(use_empty=True)
    helper = runpy.run_path(str(package / "import_blender.py"), run_name="__main__")
    nodes = helper["mat"].node_tree.nodes
    mapping, = [n for n in nodes if n.type == "MAPPING"]
    assert all(math.isclose(actual, expected, rel_tol=1e-6) for actual, expected in zip(
        mapping.inputs["Scale"].default_value, (round(stitches[0] / 5.0), stitches[1] / 12.0, 1.0)
    ))
    assert mapping.inputs["Vector"].is_linked
    assert helper["bsdf"].inputs["Alpha"].is_linked
    assert helper["bsdf"].inputs["Normal"].links[0].from_node.label == "Baked + micro normal"

    scale = helper["micro_normal_scale"]
    for old_or_unsupported in (
        {},
        {**manifest, "weave_type": "micro_rib"},
        {**manifest, "strain": None},
        {**manifest, "strain": {**manifest["strain"], "basis": "unknown"}},
        {**manifest, "strain": {**manifest["strain"], "version": True}},
        {**manifest, "strain": {**manifest["strain"], "stitches_per_uv": [100, float("inf")]}},
        {**manifest, "strain": {**manifest["strain"], "stitches_per_uv": [100.5, 2000]}},
        {**manifest, "strain": {**manifest["strain"], "stitches_per_uv": [12, 24]}},
        {**manifest, "strain": {**manifest["strain"], "stitches_per_uv": [7, 6000]}},
    ):
        assert scale(old_or_unsupported) == (6.0, 6.0, 1.0)
    print("Blender industrial PlainSheer micro-normal gauge passed")


if __name__ == "__main__":
    main()
