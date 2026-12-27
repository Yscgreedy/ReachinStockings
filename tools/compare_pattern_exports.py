"""Compare all 19 legacy files per built-in between two reachin-cli binaries."""

import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


def export(binary, recipe, directory):
    subprocess.run(
        [binary, "export", "--recipe", recipe, "--out", directory],
        stdout=subprocess.DEVNULL, check=True,
    )
    return {p.relative_to(directory): p.read_bytes()
            for p in directory.rglob("*") if p.is_file()}


def main(before, after):
    fixture = Path(__file__).resolve().parents[1] / (
        "crates/reachin-cli/tests/fixtures/explicit-legacy-decoration.rsk.json"
    )
    doc = json.loads(fixture.read_text(encoding="utf-8"))
    for pattern in ("none", "top_stripes", "polka_dot", "argyle",
                    "heart_motif", "diamond_jacquard", "eyelet_lace"):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            recipe = root / "source.rsk.json"
            doc["textile"]["pattern"] = pattern
            recipe.write_text(json.dumps(doc), encoding="utf-8")
            a = export(before, recipe, root / "before")
            b = export(after, recipe, root / "after")
            if len(a) != 19 or a != b:
                changed = [p for p in a.keys() | b.keys() if a.get(p) != b.get(p)]
                raise RuntimeError(f"{pattern}: {len(a)} baseline files, changed {changed}")
            print(pattern, "19/19 identical")


if __name__ == "__main__":
    main(*sys.argv[1:])
