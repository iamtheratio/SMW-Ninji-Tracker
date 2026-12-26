param([switch]$Test)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargo = Join-Path $HOME '.cargo\bin\cargo.exe'
$library = & (Join-Path $HOME '.cargo\bin\rustc.exe') --print target-libdir
$programs = Join-Path (Split-Path $library) 'bin'
$tools = Join-Path $PSScriptRoot 'target\tools'
$linker = Join-Path $tools 'linker'
New-Item -ItemType Directory -Force $linker | Out-Null
Copy-Item (Join-Path $programs 'llvm-ar.exe') (Join-Path $tools 'dlltool.exe')
Copy-Item (Join-Path $programs 'rust-lld.exe') (Join-Path $linker 'ld.exe')
foreach ($folder in $tools, $linker) { Copy-Item (Join-Path $programs '*.dll') $folder }
$env:PATH = "$tools;$env:PATH"
$sqlite = Join-Path $tools 'sqlite'
New-Item -ItemType Directory -Force $sqlite | Out-Null
& (Join-Path $tools 'dlltool.exe') -m i386:x86-64 -d 'settings\sqlite.def' -l (Join-Path $sqlite 'libsqlite3.a')
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:CARGO_ENCODED_RUSTFLAGS = "-C$([char]0x1f)link-arg=-B$($linker -replace '\\', '/')$([char]0x1f)-C$([char]0x1f)dlltool=$tools\dlltool.exe$([char]0x1f)--remap-path-prefix=$HOME=home$([char]0x1f)--remap-path-prefix=$PSScriptRoot=app"
if ($Test) {
    & $cargo test --workspace --locked
    exit $LASTEXITCODE
}
& $cargo build --release --workspace --locked
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$finished = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force $finished | Out-Null
Copy-Item 'target\release\ninji-settings.exe' (Join-Path $finished 'Ninji Tracker.exe')
Write-Output "Built $finished\Ninji Tracker.exe"
