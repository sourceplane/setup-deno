#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

map_target() {
  case "$1" in
    x86_64-unknown-linux-gnu) printf '%s\n' "linux amd64" ;;
    aarch64-unknown-linux-gnu) printf '%s\n' "linux arm64" ;;
    x86_64-apple-darwin) printf '%s\n' "darwin amd64" ;;
    aarch64-apple-darwin) printf '%s\n' "darwin arm64" ;;
    *)
      echo "unsupported Rust target: $1" >&2
      exit 1
      ;;
  esac
}

if [[ "$#" -eq 0 ]]; then
  set -- "$(rustc -vV | awk '/^host:/ {print $2}')"
fi

mkdir -p dist

for target in "$@"; do
  read -r goos goarch < <(map_target "$target")
  cargo build --locked --release --target "$target"
  output_dir="dist/bin/${goos}/${goarch}"
  mkdir -p "$output_dir"
  cp "target/${target}/release/setup-deno" "${output_dir}/setup-deno"
done
