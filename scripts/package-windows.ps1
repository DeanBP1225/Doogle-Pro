# Build the portable Doogle Pro 1.0 Windows x64 zip.
# The zip is the launcher only. Ungoogled Chromium is downloaded on first launch.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release -p doogle-pro
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$stage = Join-Path $root "dist\DooglePro"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Path $stage | Out-Null
New-Item -ItemType Directory -Path (Join-Path $stage "scripts") | Out-Null

Copy-Item (Join-Path $root "target\release\DooglePro.exe") $stage
Copy-Item (Join-Path $root "README.md") $stage
Copy-Item (Join-Path $root "LICENSE") $stage
New-Item -ItemType Directory -Path (Join-Path $stage "assets") | Out-Null
Copy-Item (Join-Path $root "assets\doogle.svg") (Join-Path $stage "assets\doogle.svg")
Copy-Item (Join-Path $root "assets\icons") (Join-Path $stage "assets\icons") -Recurse
Copy-Item (Join-Path $root "scripts\install-policies.ps1") (Join-Path $stage "scripts\install-policies.ps1")
New-Item -ItemType File -Path (Join-Path $stage "portable") | Out-Null

$zip = Join-Path $root "dist\DooglePro-Portable-1.0.3-rc1-windows-x64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Get-FileHash $zip -Algorithm SHA256 | Format-List
Write-Output "Wrote $zip"
