#!/usr/bin/env bash
# The caller supplies a previously resolved immutable ref; no registry fallback.
set -euo pipefail
ref=$1
out=$2
[[ "$ref" =~ ^ghcr\.io/yscgreedy/reachinstockings-blender-carrier@sha256:[a-f0-9]{64}$ ]]
digest=${ref##*@sha256:}
if [[ -n "${REACHIN_BLENDER_CARRIER_CACHE_DIR:-}" ]]; then
  cache_entry="${REACHIN_BLENDER_CARRIER_CACHE_DIR%/}/${digest}"
  if [[ -f "$cache_entry/matched-ref.txt" || -f "$cache_entry/labels.json" || -d "$cache_entry/carrier" ]]; then
    if [[ ! -f "$cache_entry/matched-ref.txt" || ! -f "$cache_entry/labels.json" || ! -d "$cache_entry/carrier" ]]; then
      echo "Incomplete Blender carrier cache entry at $cache_entry; re-seed with ci/local-runner/overlays/reachin/seed-blender-cache.ps1." >&2
      exit 1
    fi
    if [[ "$(wc -l < "$cache_entry/matched-ref.txt")" -ne 1 ]] || ! grep -Fxq "$ref" "$cache_entry/matched-ref.txt"; then
      echo "Blender carrier cache ref mismatch at $cache_entry; expected $ref." >&2
      exit 1
    fi
    unset GHCR_TOKEN
    mkdir "$out"
    cp "$cache_entry/matched-ref.txt" "$out/matched-ref.txt"
    cp "$cache_entry/labels.json" "$out/labels.json"
    mkdir "$out/carrier"
    cp -a "$cache_entry/carrier/." "$out/carrier"
    exit 0
  fi
  if ! command -v docker >/dev/null 2>&1; then
    echo "Blender carrier cache miss for $digest at $cache_entry and docker is unavailable." >&2
    echo "Run ci/local-runner/overlays/reachin/seed-blender-cache.ps1 on the host to populate the cache volume." >&2
    exit 1
  fi
fi
mkdir "$out"
export DOCKER_CONFIG
DOCKER_CONFIG=$(mktemp -d "$RUNNER_TEMP/blender-ghcr-auth.XXXXXXXX")
cleanup_auth() {
  docker logout ghcr.io >/dev/null 2>&1 || true
  # This path is the freshly allocated, run-local Docker credential directory.
  rm -rf -- "$DOCKER_CONFIG"
  test ! -e "$DOCKER_CONFIG"
}
trap cleanup_auth EXIT
printf '%s\n' "$GHCR_TOKEN" | docker login ghcr.io -u "$GITHUB_ACTOR" --password-stdin
unset GHCR_TOKEN
docker pull --platform linux/amd64 "$ref"
cleanup_auth
trap - EXIT
unset DOCKER_CONFIG
# Only Docker metadata and stopped data-container bytes are accessed here.
docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$ref" | grep -Fx "$ref" > "$out/matched-ref.txt"
test "$(wc -l < "$out/matched-ref.txt")" -eq 1
docker image inspect --format '{{json .Config.Labels}}' "$ref" > "$out/labels.json"
mkdir "$out/carrier"
cid=$(docker create "$ref" /never-run)
trap 'docker rm "$cid" >/dev/null 2>&1 || true' EXIT
docker cp "$cid:/carrier/." "$out/carrier"
