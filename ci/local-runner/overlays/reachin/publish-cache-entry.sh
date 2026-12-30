#!/bin/sh
# Verifies a staged Blender carrier cache entry in-place and atomically publishes
# it into <cache_root>/<digest_hex> on the same filesystem without disturbing any
# previously verified cache entry on error or interruption.
set -eu

if [ "$#" -ne 6 ]; then
  echo "Usage: publish-cache-entry.sh <cache_root> <digest_hex> <expected_ref> <staging_dir> <expected_archive_name> <expected_archive_sha256>" >&2
  exit 2
fi

CACHE_ROOT="$1"
DIGEST_HEX="$2"
EXPECTED_REF="$3"
STAGING_DIR="$4"
ARCHIVE_NAME="$5"
ARCHIVE_SHA256="$6"

DEST="${CACHE_ROOT%/}/${DIGEST_HEX}"
BACKUP="${CACHE_ROOT%/}/.backup-${DIGEST_HEX}-$$"

cleanup_staging() {
  if [ -d "$STAGING_DIR" ]; then
    rm -rf "$STAGING_DIR"
  fi
}

# Verify required metadata files
for f in matched-ref.txt labels.json carrier/receipt.json carrier/licenses.json "carrier/${ARCHIVE_NAME}"; do
  if [ ! -s "${STAGING_DIR}/${f}" ]; then
    echo "Cache staging verification failed: missing or empty ${f}" >&2
    cleanup_staging
    exit 1
  fi
done

ACTUAL_REF="$(tr -d '\r\n' < "${STAGING_DIR}/matched-ref.txt")"
if [ "$ACTUAL_REF" != "$EXPECTED_REF" ]; then
  echo "Cache staging verification failed: ref mismatch (${ACTUAL_REF} != ${EXPECTED_REF})" >&2
  cleanup_staging
  exit 1
fi

ACTUAL_SHA="$(sha256sum "${STAGING_DIR}/carrier/${ARCHIVE_NAME}" | awk '{print tolower($1)}')"
EXPECTED_SHA="$(printf '%s' "$ARCHIVE_SHA256" | tr '[:upper:]' '[:lower:]')"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  echo "Cache staging verification failed: archive SHA-256 mismatch (${ACTUAL_SHA} != ${EXPECTED_SHA})" >&2
  cleanup_staging
  exit 1
fi

chmod -R a+rX "$STAGING_DIR"

# Same-volume atomic swap preserving previous verified entry on failure
if [ -e "$DEST" ]; then
  rm -rf "$BACKUP"
  mv "$DEST" "$BACKUP"
  if ! mv "$STAGING_DIR" "$DEST"; then
    mv "$BACKUP" "$DEST" || true
    cleanup_staging
    echo "Cache publish failed; restored previous verified entry at ${DEST}" >&2
    exit 1
  fi
  rm -rf "$BACKUP"
else
  if ! mv "$STAGING_DIR" "$DEST"; then
    cleanup_staging
    echo "Cache publish failed moving ${STAGING_DIR} -> ${DEST}" >&2
    exit 1
  fi
fi

echo "Published verified cache entry at ${DEST}"
