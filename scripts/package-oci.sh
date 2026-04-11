#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

TINX_BIN="${TINX_BIN:-tinx}"
MANIFEST_PATH="${MANIFEST_PATH:-$ROOT_DIR/tinx.yaml}"
DIST_DIR="${DIST_DIR:-$ROOT_DIR/dist}"
OUTPUT_DIR="${OUTPUT_DIR:-$ROOT_DIR/oci}"
OCI_TAG="${OCI_TAG:-}"
IMAGE_REF="${1:-}"

if ! command -v "$TINX_BIN" >/dev/null 2>&1; then
  echo "tinx CLI not found: ${TINX_BIN}" >&2
  exit 1
fi

args=(
  release
  --manifest "$MANIFEST_PATH"
  --skip-build
  --dist "$DIST_DIR"
  --output "$OUTPUT_DIR"
)

if [[ -n "$OCI_TAG" ]]; then
  args+=(--tag "$OCI_TAG")
fi

if [[ -n "$IMAGE_REF" ]]; then
  args+=(--push "$IMAGE_REF")
fi

"$TINX_BIN" "${args[@]}"
