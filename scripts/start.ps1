$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
if (-not (Test-Path -LiteralPath 'node_modules')) { bun install --frozen-lockfile; if ($LASTEXITCODE) { exit $LASTEXITCODE } }
bun run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo run --release --locked --manifest-path server/Cargo.toml
