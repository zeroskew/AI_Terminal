# Build the RPM, install it in the Fedora VM, stop the AI Terminal running there and start the new one
# Installing needs the VM password for sudo: a window asks for it, because password questions of ssh
# don't get the Enter key in AI Terminal
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$vm = 'G:\VM\Fedora\KDE\Fedora 64-bit KDE.vmx'
$user = 'dima'
$vmrun = "${env:ProgramFiles}\VMware\VMware Workstation\vmrun.exe"
# The login key and host name of rustshot's deploy script: it's the same VM.
$key = Join-Path $env:USERPROFILE '.ssh\rustshot-vm'
$options = @('-i', $key, '-o', 'IdentitiesOnly=yes', '-o', 'ConnectTimeout=8', '-o', 'HostKeyAlias=rustshot-fedora-vm',
    '-o', 'StrictHostKeyChecking=accept-new', '-o', 'LogLevel=ERROR', '-o', 'BatchMode=yes')

function Stop-Deploy($text) {
    Write-Host $text -ForegroundColor Red
    exit 1
}

# Everything that can go wrong in the VM is checked before the build. The address can change.
if (-not (Test-Path $vmrun)) { $vmrun = "${env:ProgramFiles(x86)}\VMware\VMware Workstation\vmrun.exe" }
$ip = "$(& $vmrun getGuestIPAddress $vm)".Trim()
if ($LASTEXITCODE -ne 0 -or $ip -notmatch '^\d+\.\d+\.\d+\.\d+$') { Stop-Deploy "Can't find the VM, is it running? $ip" }
$to = "$user@$ip"
Write-Host "Fedora VM: $to"

if (-not (Test-Path $key)) {
    Start-Process ssh-keygen -ArgumentList "-q -t ed25519 -N `"`" -C fedora-vm-deploy -f `"$key`"" -NoNewWindow -Wait
    if (-not (Test-Path $key)) { Stop-Deploy "Could not make the login key." }
}
ssh @options $to true
if ($LASTEXITCODE -ne 0) {
    $public = (Get-Content "$key.pub" -Raw).Trim()
    Write-Host "This PC can't log in to the VM yet. Paste this line into Konsole in the VM, then run this script again:" -ForegroundColor Yellow
    Write-Host ""
    Write-Host "mkdir -p ~/.ssh && chmod 700 ~/.ssh && echo '$public' >> ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys && echo OK"
    Write-Host ""
    exit 1
}

# Only kept in memory.
Write-Host "Enter the password of $user in the window which opens now" -ForegroundColor Yellow
$login = Get-Credential -UserName $user -Message "Password in the Fedora VM, to install AI Terminal"
if (-not $login) { Stop-Deploy "Canceled." }
$password = $login.GetNetworkCredential().Password

# Runs something as root in the VM. PowerShell ends the line like Windows does; sudo would take the \r
# as a part of the password.
function Invoke-Root($command) {
    $password | ssh @options $to "tr -d '\r' | sudo -k -S -p '' $command"
}
Invoke-Root 'true'
if ($LASTEXITCODE -ne 0) { Stop-Deploy "The password doesn't work for sudo." }

& (Join-Path $PSScriptRoot 'Build Linux RPM.ps1')
if ($LASTEXITCODE -ne 0) { Stop-Deploy "Nothing was changed in the VM." }
$rpm = Get-ChildItem (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\ai_terminal-*.x86_64.rpm') | Sort-Object LastWriteTime | Select-Object -Last 1

scp @options $rpm.FullName "${to}:/tmp/ai_terminal.rpm"
if ($LASTEXITCODE -ne 0) { Stop-Deploy "Could not copy the package." }

Write-Host "Installing $($rpm.Name)"
# Not with rpm, that refuses packages without a signature.
Invoke-Root "dnf install -y --disablerepo='*' /tmp/ai_terminal.rpm"
if ($LASTEXITCODE -ne 0) { Stop-Deploy "Could not install the package, the old AI Terminal keeps running." }

# systemd starts it as a part of the desktop, not of this login. KillMode: Restart in the app starts a new
# process and exits, and systemd would stop that one too. No double quotes in here: PowerShell drops them.
$restart = @'
rm -f /tmp/ai_terminal.rpm
pkill -x -u $USER ai_terminal
for i in $(seq 50); do pgrep -x -u $USER ai_terminal >/dev/null || break; sleep 0.2; done
if pgrep -x -u $USER ai_terminal >/dev/null; then echo The old AI Terminal does not close.; exit 1; fi
systemd-run --user --quiet --collect -p KillMode=process /usr/bin/ai_terminal || exit 1
sleep 3
pgrep -a -x -u $USER ai_terminal
'@ -replace "`r", ''
ssh @options $to $restart
if ($LASTEXITCODE -ne 0) { Stop-Deploy "Installed, but AI Terminal doesn't run. Is $user logged in to the desktop of the VM?" }
Write-Host "DONE, $($rpm.BaseName) is running in the VM" -ForegroundColor Green
exit 0
