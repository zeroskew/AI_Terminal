# Build the Linux version on Windows and pack it as dist\ai_terminal-<version>.x86_64.rpm for Fedora
# Needs what build_linux.cmd needs. The packer goes into target\rpm-tools the first time
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$target = 'x86_64-unknown-linux-gnu'
$tools = Join-Path $root 'target\rpm-tools'
$packer = Join-Path $tools 'bin\cargo-generate-rpm.exe'

function Stop-Build($text) {
    Write-Host $text -ForegroundColor Red
    exit 1
}

if (-not (Test-Path $packer)) {
    Write-Host "Installing the RPM packer into target\rpm-tools (only once)..."
    cargo install --locked --root $tools cargo-generate-rpm@0.21.1
    if ($LASTEXITCODE -ne 0) { Stop-Build "Could not install the RPM packer." }
}

# A new version every time, so dnf sees each package as newer. "-" isn't allowed in an RPM version:
# 2026.12.31-0930 is version 2026.12.31, release 0930.
$env:AI_TERMINAL_VERSION = [DateTime]::UtcNow.ToString('yyyy.MM.dd-HHmm', [Globalization.CultureInfo]::InvariantCulture)
$version, $release = $env:AI_TERMINAL_VERSION -split '-'

& (Join-Path $root 'build_linux.cmd')
if ($LASTEXITCODE -ne 0) { Stop-Build "Build failed, there is no new package." }

# Aside first: a failure leaves the last package as it is.
$new = Join-Path $root "target\$target\rpm"
if (Test-Path $new) { Remove-Item "$new\*.rpm" }
[void](New-Item -ItemType Directory -Force $new)
& $packer --target $target --target-dir (Join-Path $root 'target') --auto-req disabled -s "version='$version'" -s "release='$release'" -o "$new\"
if ($LASTEXITCODE -ne 0) { Stop-Build "Could not make the package." }

$rpm = Get-Item "$new\*.rpm"
$dist = Join-Path $root 'dist'
Copy-Item $rpm $dist -Force -ErrorAction Stop
# Every build has another name: only the newest package stays.
Get-ChildItem "$dist\ai_terminal-*.x86_64.rpm" | Where-Object Name -ne $rpm.Name | Remove-Item
Write-Host "DONE: dist\$($rpm.Name) ($([math]::Round($rpm.Length / 1MB, 1)) MB)" -ForegroundColor Green
Write-Host "Install it on Fedora with: sudo dnf install ./$($rpm.Name)"
exit 0
