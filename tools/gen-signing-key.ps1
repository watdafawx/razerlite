#Requires -Version 7
# Create the update-signing key pair (ECDSA P-256). The private key stays in
# %USERPROFILE%\.razerlite-signing\ and is never printed or overwritten; the public key goes to
# assets\update-key.pub, which is built into the exe. A new key strands installs built with the old one.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:USERPROFILE '.razerlite-signing'
$key = Join-Path $dir 'update-signing-key.pem'
if (Test-Path $key) { throw "$key already exists; not overwriting it." }

New-Item -ItemType Directory -Force $dir | Out-Null
# Only this user may read the folder.
icacls $dir /inheritance:r /grant:r "$($env:USERDOMAIN)\$($env:USERNAME):(OI)(CI)F" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "couldn't restrict access to $dir" }

$ec = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
$bytes = [Text.Encoding]::ASCII.GetBytes($ec.ExportPkcs8PrivateKeyPem())
$file = [IO.File]::Open($key, [IO.FileMode]::CreateNew)
try { $file.Write($bytes) } finally { $file.Dispose() }

$q = $ec.ExportParameters($false).Q
$pub = Join-Path $PSScriptRoot '..\assets\update-key.pub'
Set-Content -Path $pub -Value ([Convert]::ToHexString([byte[]]($q.X + $q.Y)).ToLower())
Write-Host "Private key: $key (back it up)"
Write-Host "Public key:  $((Resolve-Path $pub).Path) (commit it)"
