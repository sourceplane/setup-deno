#!/usr/bin/env bash
set -euo pipefail

IMAGE_REF="${1:-ghcr.io/<org>/setup-deno:v0.1.0}"

docker push "${IMAGE_REF}"
