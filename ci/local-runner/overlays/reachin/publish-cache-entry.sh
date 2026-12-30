#!/bin/sh
# Content-addressed Blender carrier cache publisher (POSIX sh, Alpine/Ubuntu/Git Bash).
#
# Guarantees zero disruption for already-verified entries:
#   - Acquires an exclusive same-volume lock directory before inspecting/publishing.
#   - An existing entry is a strict no-op only if verified and its metadata
#     matches the fresh staging from the same immutable carrier digest.
#   - If <cache_root>/<digest_hex> already exists and is corrupted, refuses live
#     replacement unless --repair is explicitly passed (maintenance window).
#   - For first-time publish, verifies staging completely before a single atomic
#     same-filesystem rename into <cache_root>/<digest_hex>.
set -eu

REPAIR=0
if [ "${1:-}" = "--repair" ]; then
  REPAIR=1
  shift
fi

if [ "$#" -ne 6 ]; then
  echo "Usage: publish-cache-entry.sh [--repair] <cache_root> <digest_hex> <expected_ref> <staging_dir> <expected_archive_name> <expected_archive_sha256>" >&2
  exit 2
fi

CACHE_ROOT="$1"
DIGEST_HEX="$2"
EXPECTED_REF="$3"
STAGING_DIR="$4"
ARCHIVE_NAME="$5"
ARCHIVE_SHA256="$6"

DEST="${CACHE_ROOT%/}/${DIGEST_HEX}"
LOCK_DIR="${CACHE_ROOT%/}/.lock-${DIGEST_HEX}"
CORRUPT_BACKUP="${CACHE_ROOT%/}/.corrupt-${DIGEST_HEX}-$$"
HAVE_LOCK=0

cleanup() {
  if [ -d "$STAGING_DIR" ]; then
    rm -rf "$STAGING_DIR"
  fi
  if [ "$HAVE_LOCK" -eq 1 ] && [ -d "$LOCK_DIR" ]; then
    rmdir "$LOCK_DIR" 2>/dev/null || true
  fi
}
trap cleanup EXIT

# Exclusive same-volume lock (prevents concurrent seeders racing on one digest)
if ! mkdir "$LOCK_DIR" 2>/dev/null; then
  echo "Cache publish locked: another seeder holds ${LOCK_DIR}" >&2
  exit 1
fi
HAVE_LOCK=1

detect_json_validator() {
  if command -v python3 >/dev/null 2>&1 && python3 -c "import json" >/dev/null 2>&1; then
    echo "python3"
    return 0
  fi
  if command -v python >/dev/null 2>&1 && python -c "import json" >/dev/null 2>&1; then
    echo "python"
    return 0
  fi
  if command -v jq >/dev/null 2>&1 && jq -n '{}' >/dev/null 2>&1; then
    echo "jq"
    return 0
  fi
  return 1
}

JSON_TOOL="$(detect_json_validator || true)"
if [ -z "$JSON_TOOL" ]; then
  echo "Verification failed: no strict JSON parser found (need python3, python, or jq; use helper image python:3.12-alpine)." >&2
  exit 1
fi

is_json_object_file() {
  _jf="$1"
  [ -s "$_jf" ] || return 1
  if [ "$JSON_TOOL" = "jq" ]; then
    jq -e 'type == "object"' "$_jf" >/dev/null 2>&1
    return $?
  fi
  "$JSON_TOOL" -c 'import json, sys; d = json.load(open(sys.argv[1], encoding="utf-8")); assert isinstance(d, dict)' "$_jf" >/dev/null 2>&1
}

is_nonempty_json_array_file() {
  _jf="$1"
  [ -s "$_jf" ] || return 1
  if [ "$JSON_TOOL" = "jq" ]; then
    jq -e 'type == "array" and length > 0' "$_jf" >/dev/null 2>&1
    return $?
  fi
  "$JSON_TOOL" -c 'import json, sys; d = json.load(open(sys.argv[1], encoding="utf-8")); assert isinstance(d, list) and len(d) > 0' "$_jf" >/dev/null 2>&1
}

verify_entry() {
  _dir="$1"
  for _f in matched-ref.txt labels.json carrier/receipt.json carrier/licenses.json "carrier/${ARCHIVE_NAME}"; do
    if [ ! -s "${_dir}/${_f}" ]; then
      echo "Verification failed (${_dir}): missing or empty ${_f}" >&2
      return 1
    fi
  done

  # Production schema (ci/blender/carrier.py & consume.py):
  #   labels.json and carrier/receipt.json -> JSON object
  #   carrier/licenses.json                -> non-empty JSON array
  for _jf in labels.json carrier/receipt.json; do
    if ! is_json_object_file "${_dir}/${_jf}"; then
      echo "Verification failed (${_dir}): invalid JSON object in ${_jf}" >&2
      return 1
    fi
  done
  if ! is_nonempty_json_array_file "${_dir}/carrier/licenses.json"; then
    echo "Verification failed (${_dir}): carrier/licenses.json must be a non-empty JSON array" >&2
    return 1
  fi

  _actual_ref="$(tr -d '\r\n' < "${_dir}/matched-ref.txt")"
  if [ "$_actual_ref" != "$EXPECTED_REF" ]; then
    echo "Verification failed (${_dir}): ref mismatch (${_actual_ref} != ${EXPECTED_REF})" >&2
    return 1
  fi

  _actual_sha="$(sha256sum "${_dir}/carrier/${ARCHIVE_NAME}" | awk '{print tolower($1)}')"
  _expected_sha="$(printf '%s' "$ARCHIVE_SHA256" | tr '[:upper:]' '[:lower:]')"
  if [ "$_actual_sha" != "$_expected_sha" ]; then
    echo "Verification failed (${_dir}): archive SHA-256 mismatch (${_actual_sha} != ${_expected_sha})" >&2
    return 1
  fi
  return 0
}

metadata_matches_staging() {
  # Staging comes from the digest-pinned image. Check the exact copied
  # metadata, not just its JSON shape, before keeping an existing entry.
  for _metadata in labels.json carrier/receipt.json carrier/licenses.json; do
    if ! cmp -s "$DEST/$_metadata" "$STAGING_DIR/$_metadata"; then
      echo "Verification failed (${DEST}): ${_metadata} differs from staged carrier" >&2
      return 1
    fi
  done
}

if [ -e "$DEST" ]; then
  if verify_entry "$DEST" && metadata_matches_staging; then
    echo "Verified existing cache entry at ${DEST}; no-op."
    exit 0
  fi
  if [ "$REPAIR" -ne 1 ]; then
    echo "Existing cache entry at ${DEST} is corrupted; refusing live replacement without --repair during a maintenance window." >&2
    exit 1
  fi
  # Explicit maintenance-window repair: verify replacement completely BEFORE touching DEST
  if ! verify_entry "$STAGING_DIR"; then
    echo "Repair aborted: staged replacement failed verification; leaving ${DEST} unchanged." >&2
    exit 1
  fi
  chmod -R a+rX "$STAGING_DIR"
  rm -rf "$CORRUPT_BACKUP"
  mv "$DEST" "$CORRUPT_BACKUP"
  if ! mv "$STAGING_DIR" "$DEST"; then
    mv "$CORRUPT_BACKUP" "$DEST" || true
    echo "Repair publish failed; restored ${DEST}." >&2
    exit 1
  fi
  rm -rf "$CORRUPT_BACKUP"
  echo "Repaired verified cache entry at ${DEST}"
  exit 0
fi

# First-time publish: verify staging completely, then single atomic same-volume rename
if ! verify_entry "$STAGING_DIR"; then
  exit 1
fi
chmod -R a+rX "$STAGING_DIR"
mv "$STAGING_DIR" "$DEST"
echo "Published verified cache entry at ${DEST}"
