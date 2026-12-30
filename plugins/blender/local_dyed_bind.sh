#!/usr/bin/env bash
# Reuse the binaries built by the native and retained dye steps.
set -euo pipefail
root=$(mktemp -d "${RUNNER_TEMP:-/tmp}/blender-local-dyed.XXXXXXXX")
build=$(realpath -e "${CARGO_TARGET_DIR:-target}/release")
bridge="$build/examples/blender_native_stockings"
lib="$build/libreachin_ffi.so"
test -x "$bridge" && test -x "$build/reachin-cli" && test -f "$lib" || exit 1
for phase in 0 1; do
  export RS_LOCAL_DYE_COLD="$phase" BLENDER_USER_RESOURCES="$root/home-$phase"
  export BLENDER_USER_SCRIPTS="$BLENDER_USER_RESOURCES/scripts"
  mkdir -p "$BLENDER_USER_SCRIPTS"
  blender --background --factory-startup --threads 2 --python-exit-code 1 \
    --python plugins/blender/test_local_dyed_bind_addon.py -- "$bridge" "$root/review" "$lib" \
    2>&1 | tee "$root/$phase.log"
done
test -s "$root/review/placed-dyed.blend"
test ! -e "$root/review/retained"
python3 plugins/blender/check_local_dyed_bind.py "$root/0.log" "$root/1.log"
