#!/usr/bin/env bash
set -euo pipefail
root=$1
image=$2
archive=$(python3 - "$root/context/receipt.json" <<'PYCODE'
import sys
from pathlib import Path
sys.path.insert(0, 'ci/blender')
from carrier import load_json, profile_for
receipt = load_json(Path(sys.argv[1]))
profile = profile_for(receipt['version'])
if receipt['archive'] != profile.archive:
    raise ValueError('invalid archive identity')
print(profile.archive)
PYCODE
)
docker build --build-arg "BLENDER_ARCHIVE=$archive" --network none --no-cache --label org.opencontainers.image.source=https://github.com/Yscgreedy/ReachinStockings --label org.opencontainers.image.documentation=https://github.com/Yscgreedy/ReachinStockings/blob/main/ci/blender/README.md --tag "$image" "$root/context"
mkdir "$root/readback"
cid=$(docker create "$image" /never-run)
trap 'docker rm "$cid" >/dev/null 2>&1 || true' EXIT
docker cp "$cid:/carrier/." "$root/readback"
python3 ci/blender/carrier.py readback --context "$root/context" --readback "$root/readback"
