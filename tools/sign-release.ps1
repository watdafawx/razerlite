#Requires -Version 7
# Sign a release exe: writes <exe>.sig, an ECDSA P-256 signature of "razerlite <tag> <sha256 of exe>".
# The tag is signed too, so an old exe can't be passed off as a newer release.
# The private key (PEM) comes from the environment variable RAZERLITE_SIGNING_KEY.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Tag,
    [string]$PublicKey = (Join-Path $PSScriptRoot '..\assets\update-key.pub')
)
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($env:RAZERLITE_SIGNING_KEY)) { throw 'RAZERLITE_SIGNING_KEY is not set: refusing to make an unsigned release.' }

$ec = [Security.Cryptography.ECDsa]::Create()
$ec.ImportFromPem($env:RAZERLITE_SIGNING_KEY)
# A key that doesn't match the built-in one would make every install reject the release.
$q = $ec.ExportParameters($false).Q
$pub = [Convert]::ToHexString([byte[]]($q.X + $q.Y)).ToLower()
if ($pub -ne (Get-Content -Raw $PublicKey).Trim()) { throw "The signing key doesn't match $PublicKey." }

$path = (Resolve-Path $Exe).Path
$hash = (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
$sig = $ec.SignData([Text.Encoding]::UTF8.GetBytes("razerlite $Tag $hash"), [Security.Cryptography.HashAlgorithmName]::SHA256)
[IO.File]::WriteAllBytes("$path.sig", $sig)
Write-Host "Signed $path for $Tag"
