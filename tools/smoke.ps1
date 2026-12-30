param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$exePath = (Resolve-Path -LiteralPath $Exe).Path
$runDir = Join-Path ([IO.Path]::GetTempPath()) ('neo-smoke-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($runDir) | Out-Null
$before = $env:APPDATA
try {
    $env:APPDATA = Join-Path $runDir 'profile'
    $copy = Join-Path $runDir 'LCTA_ToolboxNeo.exe'
    Copy-Item -LiteralPath $exePath -Destination $copy
    $data = Join-Path $env:APPDATA 'LCTA_ToolboxNeo'
    foreach ($mode in @('--self-test','--ui-smoke','--launcher-smoke','--game-enhancement-smoke')) {
      $p = Start-Process -FilePath $copy -ArgumentList $mode -WorkingDirectory $runDir -WindowStyle Hidden -PassThru
      if (!$p.WaitForExit(30000)) { throw "Test timed out in $mode" }
      if ($p.ExitCode -ne 0) { throw "Startup failed in $mode" }
    }
    $r = Get-Content (Join-Path $data 'logs/self-test.json') -Raw | ConvertFrom-Json
    if (!$r.ok) { throw 'self-test failed' }
    $r
    if (!(Test-Path (Join-Path $data 'logs/ui-ready.json'))) {throw 'Vue not ready'}
    $session = Get-Content (Join-Path $data 'logs/session.json') -Raw | ConvertFrom-Json
    if (!$session.success) { throw 'Launcher fixture did not finish' }
    $enhancement = Get-Content (Join-Path $data 'logs/game-enhancement-smoke.json') -Raw | ConvertFrom-Json
    if (!$enhancement.stopped -or !$enhancement.restored -or $enhancement.abi -ne 1 -or $enhancement.events -lt 4) {
        throw 'Offline game enhancement host did not finish'
    }
    $enhancement
    $unexpected = @(Get-ChildItem -LiteralPath $runDir -Force | Where-Object { $_.Name -notin @('LCTA_ToolboxNeo.exe','profile') })
    if ($unexpected.Count) { throw "Unexpected output: $($unexpected.Name)" }
    "Runtime smoke passed: $data"
} finally {
    $env:APPDATA = $before
}
