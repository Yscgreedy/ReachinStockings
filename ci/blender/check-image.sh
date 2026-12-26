#!/usr/bin/env bash
set -euo pipefail
root=$1
image=$2
metadata=$(python3 - "$root/context/receipt.json" <<'PYCODE'
import sys
from pathlib import Path
sys.path.insert(0, 'ci/blender')
from carrier import SOURCE_BASE, digest, load_json, profile_for, validate_source_receipt
receipt = load_json(Path(sys.argv[1]))
profile = profile_for(receipt['version'])
if receipt['archive'] != profile.archive:
    raise ValueError('invalid archive identity')
print(profile.archive)
source = receipt.get('corresponding_source')
if source is not None:
    pinned = source['receipt']
    validate_source_receipt(pinned, profile)
    for spec, record in zip(profile.sources, pinned['sources'], strict=True):
        print(SOURCE_BASE + spec.name)
        print(digest(record['sha256']))
PYCODE
)
mapfile -t fields <<< "$metadata"
labels=(--label org.opencontainers.image.source=https://github.com/Yscgreedy/ReachinStockings
        --label org.opencontainers.image.documentation=https://github.com/Yscgreedy/ReachinStockings/blob/main/ci/blender/README.md
        --label io.reachinstockings.blender.license-info=https://www.blender.org/about/license/)
if [[ ${#fields[@]} -eq 5 ]]; then
  labels+=(--label "io.reachinstockings.blender.source.plain.url=${fields[1]}"
           --label "io.reachinstockings.blender.source.plain.sha256=${fields[2]}"
           --label "io.reachinstockings.blender.source.complete.url=${fields[3]}"
           --label "io.reachinstockings.blender.source.complete.sha256=${fields[4]}")
else
  test "${#fields[@]}" -eq 1  # bootstrap without a reviewed pin, no publication
fi
docker build --build-arg "BLENDER_ARCHIVE=${fields[0]}" --network none --no-cache "${labels[@]}" --tag "$image" "$root/context"
docker image inspect --format '{{json .Config.Labels}}' "$image" > "$root/image-labels.json"
python3 - "$root/context/receipt.json" "$root/image-labels.json" <<'PYCODE'
import sys
from pathlib import Path
sys.path.insert(0, 'ci/blender')
from carrier import load_json
receipt, labels = (load_json(Path(path)) for path in sys.argv[1:])
required = {'org.opencontainers.image.source': 'https://github.com/Yscgreedy/ReachinStockings',
            'org.opencontainers.image.documentation': 'https://github.com/Yscgreedy/ReachinStockings/blob/main/ci/blender/README.md',
            'io.reachinstockings.blender.license-info': 'https://www.blender.org/about/license/'}
source = receipt.get('corresponding_source')
if source is not None:
    for kind, record in zip(('plain', 'complete'), source['receipt']['sources'], strict=True):
        required[f'io.reachinstockings.blender.source.{kind}.url'] = record['url']
        required[f'io.reachinstockings.blender.source.{kind}.sha256'] = record['sha256']
if not isinstance(labels, dict) or any(labels.get(key) != value for key, value in required.items()):
    raise ValueError('carrier OCI source provenance labels mismatch')
print('carrier OCI source provenance labels verified')
PYCODE
mkdir "$root/readback"
cid=$(docker create "$image" /never-run)
trap 'docker rm "$cid" >/dev/null 2>&1 || true' EXIT
docker cp "$cid:/carrier/." "$root/readback"
python3 ci/blender/carrier.py readback --context "$root/context" --readback "$root/readback"
