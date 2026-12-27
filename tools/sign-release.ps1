# Run as the publisher. The key never leaves Windows user protection on disk.
param([switch]$Initialize,[string]$Artifact,[string]$DownloadUrl,[string]$Version)
$ErrorActionPreference='Stop'
$keyFolder = Join-Path $env:APPDATA 'LCTA_ToolboxNeo-Publisher'
$keyPath = Join-Path $keyFolder 'signing.dpapi'
$public = Join-Path $PSScriptRoot '../src-tauri/update.pub'
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser
if ($Initialize) {
    if ((Test-Path -LiteralPath $keyPath) -or (Test-Path -LiteralPath $public)) { throw 'Refusing to replace an existing signing identity' }
    [IO.Directory]::CreateDirectory($keyFolder) | Out-Null
    $keys = node -e "const kp=require('node:crypto').generateKeyPairSync('ed25519');console.log(JSON.stringify({private:kp.privateKey.export({type:'pkcs8',format:'der'}).toString('base64'),public:kp.publicKey.export({format:'jwk'}).x}))" | ConvertFrom-Json
    if ($LASTEXITCODE -or !$keys.public) { throw 'Cannot generate key pair' }
    $encrypted=[Security.Cryptography.ProtectedData]::Protect([Convert]::FromBase64String($keys.private),$null,$scope)
    [IO.File]::WriteAllBytes($keyPath,$encrypted)
    [IO.File]::WriteAllText($public,$keys.public)
    Write-Output "Initialized local publisher identity. Keep $keyPath private."
    return
}
if (!$Artifact -or !$DownloadUrl.StartsWith('https://')) { throw 'Provide -Artifact and HTTPS -DownloadUrl' }
$exe=Get-Item -LiteralPath $Artifact
if (!$Version) { $Version = (Get-Content (Join-Path $PSScriptRoot '../package.json') -Raw | ConvertFrom-Json).version }
$payload = [ordered]@{product='LCTA_ToolboxNeo';version=$Version;target='windows-x86_64';url=$DownloadUrl;length=$exe.Length;sha256=(Get-FileHash -LiteralPath $exe.FullName -Algorithm SHA256).Hash.ToLowerInvariant()} | ConvertTo-Json -Compress
$bytes=[Text.Encoding]::UTF8.GetBytes($payload)
$secret=[Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath),$null,$scope)
try {
    $payload64=[Convert]::ToBase64String($bytes)
    $inputJson = @{key=[Convert]::ToBase64String($secret);payload=$payload64;public=[IO.File]::ReadAllText($public)}|ConvertTo-Json -Compress
    $signature=$inputJson | node -e "const c=require('node:crypto');const o=JSON.parse(require('fs').readFileSync(0,'utf8'));const k=c.createPrivateKey({format:'der',type:'pkcs8',key:Buffer.from(o.key,'base64')});if(c.createPublicKey(k).export({format:'jwk'}).x!==o.public) process.exit(2);console.log(c.sign(null,Buffer.from(o.payload,'base64'),k).toString('base64'))"
    if ($LASTEXITCODE -or !$signature) { throw 'Manifest signing failed or public key mismatch' }
    $manifest=Join-Path $exe.Directory.FullName 'latest.json'
    [IO.File]::WriteAllText($manifest,(@{payload=$payload64;signature=$signature}|ConvertTo-Json -Compress))
    Write-Output $manifest
} finally { [array]::Clear($secret,0,$secret.Length); $inputJson=$null }
