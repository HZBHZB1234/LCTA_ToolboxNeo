param([switch]$Check)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '../..')
try {
  $arch = 'x86_64-pc-windows-msvc'
  cargo build --locked --release -p neo-game-native --target $arch
  if ($LASTEXITCODE) { throw 'Native build failed' }
  if ($Check) {
    cargo test --locked --release -p neo-game-enhancement -p neo-game-native
    if ($LASTEXITCODE) { throw 'Native tests failed' }
  }
  $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
  Get-FileHash -LiteralPath (Join-Path $target "$arch/release/neo_game_native.dll") -Algorithm SHA256
} finally { Pop-Location }
