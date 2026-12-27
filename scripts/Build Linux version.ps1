# Build the Linux version on Windows into dist\ (ai_terminal and its release zip), without publishing
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$root = (git rev-parse --show-toplevel) -replace '/', '\'
if (-not $root) { Write-Host "Not inside a git repository." -ForegroundColor Red; exit 1 }
Set-Location $root

# build_linux.cmd does it all: fetches its build tools on the first run, cross-compiles and zips.
$cmd = Join-Path $root 'build_linux.cmd'
if (-not (Test-Path $cmd)) { Write-Host "build_linux.cmd not found in $root." -ForegroundColor Red; exit 1 }
& $cmd @args
$code = $LASTEXITCODE
if ($code -eq 0) { Write-Host "DONE" -ForegroundColor Green }
exit $code
