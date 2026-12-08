# Build a Windows zip for one target: tinyeditor.exe plus licenses.
#
# Usage: scripts/bundle-windows.ps1 [-Target x86_64-pc-windows-msvc|aarch64-pc-windows-msvc]
#
# Writes dist/tinyeditor-<target>.zip (override the directory with TINYEDITOR_DIST).
# TINYEDITOR_BIN, or -Bin, skips cargo and packages that file instead.
# WINDOWS_CERTIFICATE_THUMBPRINT plus the Windows SDK signtool signs tinyeditor.exe.
param(
  [string]$Target = "",
  [string]$Bin = $env:TINYEDITOR_BIN
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Target) {
  if ([Environment]::Is64BitOperatingSystem -and $env:PROCESSOR_ARCHITECTURE -eq "ARM64") {
    $Target = "aarch64-pc-windows-msvc"
  } else {
    $Target = "x86_64-pc-windows-msvc"
  }
}

$artifact = switch ($Target) {
  "x86_64-pc-windows-msvc" { "tinyeditor-x86_64-pc-windows-msvc.zip" }
  "aarch64-pc-windows-msvc" { "tinyeditor-aarch64-pc-windows-msvc.zip" }
  default { throw "scripts/bundle-windows.ps1 does not build $Target." }
}

if (-not $Bin) {
  $wrapper = Join-Path (Split-Path -Parent $root) "packages/octocode-native/scripts/build-slot.cjs"
  if (-not $env:CI -and (Test-Path $wrapper)) {
    if (-not $env:OCTOCODE_LANE) { $env:OCTOCODE_LANE = "tinyeditor-release" }
    & node $wrapper -- cargo build --release --locked -p tiny-app --target $Target
  } else {
    & cargo build --release --locked -p tiny-app --target $Target
  }
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  $Bin = Join-Path $root "target/$Target/release/tinyeditor.exe"
}

if (-not (Test-Path -LiteralPath $Bin)) {
  throw "Binary missing: $Bin"
}

$dist = if ($env:TINYEDITOR_DIST) { $env:TINYEDITOR_DIST } else { Join-Path $root "dist" }
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("tinyeditor-" + [guid]::NewGuid().ToString("n"))
New-Item -ItemType Directory -Path (Join-Path $stage "fonts") -Force | Out-Null
Copy-Item -LiteralPath $Bin -Destination (Join-Path $stage "tinyeditor.exe")
Copy-Item -LiteralPath (Join-Path $root "LICENSE") -Destination (Join-Path $stage "LICENSE")
$fontDir = Join-Path $root "crates/tiny-app/assets/fonts"
foreach ($name in @("LICENSE-Hack.txt", "LICENSE-Inter.txt", "LICENSE-codicons.txt", "LICENSE-providers.txt")) {
  Copy-Item -LiteralPath (Join-Path $fontDir $name) -Destination (Join-Path $stage "fonts/$name")
}

$thumb = $env:WINDOWS_CERTIFICATE_THUMBPRINT
if ($thumb) {
  $signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
  if (-not $signtool) { throw "signtool.exe was not found." }
  & $signtool sign /sha1 $thumb /tr http://timestamp.digicert.com /td sha256 /fd sha256 (Join-Path $stage "tinyeditor.exe")
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

New-Item -ItemType Directory -Path $dist -Force | Out-Null
$zip = Join-Path $dist $artifact
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip)
Remove-Item -LiteralPath $stage -Recurse -Force
Write-Output $zip
