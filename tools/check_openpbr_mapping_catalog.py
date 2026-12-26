"""Validate the #99 source-audit catalog without claiming runtime conformance."""
import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def validate(catalog):
    assert catalog["schema"] == "reachin-openpbr-mapping-v1"
    statuses = set(catalog["status_meaning"])
    routes = catalog["route_order"]
    assert routes == ["studio", "blender", "ue_substrate", "ue_default_lit"]
    sources = catalog["sources"]
    for key, source in sources.items():
        path = (ROOT / source["path"]).resolve()
        assert path.is_relative_to(ROOT), (key, path)
        contents = path.read_text(encoding="utf-8")
        for anchor in source["anchors"]:
            assert anchor in contents, (key, path, anchor)
    keys = set()
    for field in catalog["fields"]:
        assert field["key"] not in keys, field["key"]
        keys.add(field["key"])
        a, b = field["range"]
        assert math.isfinite(a) and math.isfinite(b) and a < b
        assert field["recipe"]
        assert set(field["routes"]) == set(routes), field["key"]
        for entry in field["routes"].values():
            assert entry["status"] in statuses and entry["source"] in sources
            assert entry["target"] and entry["detail"]
    assert {
        "specular_roughness", "specular_weight", "specular_ior", "specular_color",
        "coat_weight", "coat_roughness", "coat_ior", "coat_color", "coat_darkening",
        "coat_roughness_anisotropy", "fuzz_weight", "fuzz_roughness", "fuzz_color",
        "specular_roughness_anisotropy", "base_diffuse_roughness", "geometry_opacity",
    } <= keys
    return {"schema": catalog["schema"], "fields": len(keys), "routes": len(routes),
            "anchor_count": sum(len(x["anchors"]) for x in sources.values()),
            "evidence": "catalog_structure_and_source_anchors_only"}


if __name__ == "__main__":
    fixture = ROOT / "validation" / "openpbr-mapping-v1" / "baseline.json"
    print(json.dumps(validate(json.loads(fixture.read_text(encoding="utf-8"))), sort_keys=True))
