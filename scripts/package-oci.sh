#!/usr/bin/env bash
set -euo pipefail

IMAGE_REF="${1:-ghcr.io/<org>/setup-deno:v0.1.0}"

mkdir -p dist
cargo build --release
cp target/release/setup-deno dist/setup-deno

docker build -f packaging/Dockerfile -t "${IMAGE_REF}" .

echo "Built ${IMAGE_REF}"
