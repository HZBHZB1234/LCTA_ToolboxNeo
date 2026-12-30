param([switch]$Check)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
$before = $env:NEO_GAME_NATIVE_DLL
try {
  if (!(Test-Path node_modules)) { npm ci; if ($LASTEXITCODE) { throw 'npm ci failed' } }
  npm run build
  if ($LASTEXITCODE) { throw 'UI build failed' }
  & ./native/game-enhancement/build.ps1
  $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
  $env:NEO_GAME_NATIVE_DLL = (Resolve-Path -LiteralPath (Join-Path $target 'x86_64-pc-windows-msvc/release/neo_game_native.dll')).Path
  if ($Check) {
    cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded
    if ($LASTEXITCODE) { throw 'Rust tests failed' }
    npm test
    if ($LASTEXITCODE) { throw 'UI tests failed' }
  }
  cargo build --locked --release -p lcta-neo --features game-enhancement-embedded
  if ($LASTEXITCODE) { throw 'Rust build failed' }
  [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot "release")) | Out-Null
  Copy-Item -LiteralPath (Join-Path $target "release/LCTA_ToolboxNeo.exe") -Destination release -Force
  Get-FileHash -LiteralPath release/LCTA_ToolboxNeo.exe -Algorithm SHA256
} finally {
  $env:NEO_GAME_NATIVE_DLL = $before
  Pop-Location
}
