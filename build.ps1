# Builds the app and its setup program into .\dist
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
# Link the C runtime into the exe, and keep this computer's folder names out of it.
$env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$PSScriptRoot=.") -join [char]0x1f
$env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
cargo build --release --locked
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:LEVIOSA_EXE = Join-Path $env:CARGO_TARGET_DIR 'release\leviosa.exe'
cargo build --release --locked --manifest-path setup\Cargo.toml
if ($LASTEXITCODE) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item $env:LEVIOSA_EXE 'dist\Leviosa-Software-portable.exe' -Force
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\leviosa-setup.exe') 'dist\Leviosa-Software-Setup.exe' -Force
Get-FileHash dist\*.exe -Algorithm SHA256 | ForEach-Object { "$($_.Hash.ToLower())  $(Split-Path $_.Path -Leaf)" } | Set-Content dist\SHA256SUMS.txt
