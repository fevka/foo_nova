# Builds Nova and packs it as foo_nova.fb2k-component (a zip with the 64-bit DLL at x64/foo_nova.dll).
# Usage:  powershell -File package.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo test --release
if ($LASTEXITCODE -ne 0) { throw "tests failed" }
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
New-Item -ItemType Directory 'dist' -Force | Out-Null
$out = Join-Path $PSScriptRoot 'dist\foo_nova.fb2k-component'
Remove-Item $out -ErrorAction SilentlyContinue
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
# Compress-Archive in Windows PowerShell 5.1 writes "x64\" entry names; foobar2000 expects "x64/".
$zip = [IO.Compression.ZipFile]::Open($out, 'Create')
try {
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $PSScriptRoot 'target\release\foo_nova.dll'), 'x64/foo_nova.dll', 'Optimal')
} finally { $zip.Dispose() }
"packed $out ({0:N0} bytes)" -f (Get-Item $out).Length
