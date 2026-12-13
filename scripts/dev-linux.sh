#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

export RUST_LOG="${RUST_LOG:-info,aura_app=debug,aura_gui=debug,aura_backend_linux=debug}"
exec cargo run -p aura-app --bin auraeq -- "$@"
