#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/5] Checking formatting..."
cargo fmt --all -- --check

echo "==> [2/5] Running cargo check --workspace..."
cargo check --workspace

echo "==> [3/5] Running clippy (-D warnings)..."
cargo clippy --workspace --all-targets -- -D warnings

echo "==> [4/5] Running workspace tests..."
cargo test --workspace

echo "==> [5/5] Building release binary..."
cargo build --release

echo "All AuraEQ validation checks passed!"
