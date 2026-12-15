#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -d node_modules ]; then bun install --frozen-lockfile; fi
bun run build
exec cargo run --release --locked --manifest-path server/Cargo.toml
