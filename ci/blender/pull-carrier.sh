#!/usr/bin/env bash
# The caller supplies a previously resolved immutable ref; no registry fallback.
set -euo pipefail
ref=$1
out=$2
[[ "$ref" =~ ^ghcr\.io/yscgreedy/reachinstockings-blender-carrier@sha256:[a-f0-9]{64}$ ]]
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
