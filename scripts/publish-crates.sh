#!/usr/bin/env bash
# Publishes Kento workspace crates to crates.io in strict topological dependency order.
#
# Usage:
#   ./scripts/publish-crates.sh --dry-run   # verify packaging without uploading
#   ./scripts/publish-crates.sh             # publish all crates (requires `cargo login`)

set -euo pipefail

DRY_RUN=0
if [[ "${1:-}" == "--dry-run" ]]; then
  DRY_RUN=1
fi

CRATES=(
  kento-color
  kento-core
  kento-parser
  kento-resolver
  kento-plugin
  kento-plugin-sdk
  kento-plugin-wasm
  kento-compiler
  kento-lsp
  kento-mcp
  kento-wasm
  kento-cli
)

for crate in "${CRATES[@]}"; do
  echo "==> ${crate}"
  if [[ "$DRY_RUN" -eq 1 ]]; then
    cargo package -p "$crate" --allow-dirty
  else
    cargo publish -p "$crate"
    echo "    waiting 15s for crates.io index propagation..."
    sleep 15
  fi
done

echo "Done."
