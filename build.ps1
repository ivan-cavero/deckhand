<#
.SYNOPSIS
  Builds Deckhand for Windows and packs it as dist/deckhand-<version>-windows-x64.zip.
.PARAMETER Test
  Run fmt, clippy and the test suite before building.
#>
param([switch]$Test)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Run($what, [scriptblock]$cmd) {
    Write-Host "==> $what"
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}

if ($Test) {
    Run 'cargo fmt --check'  { cargo fmt --all -- --check }
    Run 'cargo clippy'       { cargo clippy --workspace --all-targets -- -D warnings }
    Run 'cargo test'         { cargo test --workspace }
}

Run 'cargo build --release' { cargo build --release -p streamdock-daemon -p streamdock-ui }

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$name = "deckhand-$version-windows-x64"
$stage = Join-Path 'dist' $name
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item target/release/studio.exe, target/release/sdd.exe $stage
Copy-Item README.md, LICENSE $stage
Copy-Item apps/studio/assets/NOTICE.md (Join-Path $stage 'NOTICE.md')

$zip = Join-Path 'dist' "$name.zip"
Remove-Item $zip -Force -ErrorAction SilentlyContinue
Compress-Archive -Path $stage -DestinationPath $zip
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content (Join-Path 'dist' "$name.zip.sha256") -Encoding ascii

Write-Host ""
Write-Host "Built $zip"
Write-Host "SHA-256 $hash"
