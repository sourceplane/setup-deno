#!/usr/bin/env bash
set -euo pipefail

BIN_DIR="${TINX_BIN_DIR:-$(pwd)/.tinx/bin}"
VERSION="${DENO_VERSION:-v2.4.0}"

cargo run -- --version "${VERSION}" --bin-dir "${BIN_DIR}"
"${BIN_DIR}/deno" --version
