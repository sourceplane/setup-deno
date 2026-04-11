#!/usr/bin/env bash
set -euo pipefail

IMAGE_REF="${1:-ghcr.io/<org>/setup-deno:v0.1.0}"

if ! command -v tinx >/dev/null 2>&1; then
  echo "tinx CLI is required (https://github.com/sourceplane/tinx)." >&2
  exit 1
fi

mkdir -p dist
cargo build --release
cp target/release/setup-deno dist/setup-deno

tinx release \
  --manifest provider/provider.yaml \
  --main ./dist/setup-deno \
  --dist ./dist \
  --output ./oci \
  --push "${IMAGE_REF}"

echo "Published ${IMAGE_REF}"
