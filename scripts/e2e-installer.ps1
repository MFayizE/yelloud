<#
.SYNOPSIS
  End-to-end verification of the Yelloud Windows NSIS installer:
  silent install -> staged files + helper status + registry + shm -> silent uninstall -> clean state.
  Intended for elevated ephemeral Windows CI runners (`windows-latest`).
#>
param(
  [Parameter(Mandatory = $true)]
  [string]$InstallerExe
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $InstallerExe)) {
  throw "Installer not found at: $InstallerExe"
}

$installDir = Join-Path $env:ProgramFiles "Yelloud"
$shmPath = "C:\ProgramData\Yelloud\state.shm"
$clsidKey = "HKLM:\SOFTWARE\Classes\CLSID\{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}"
$audioKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Audio"
$serviceName = "YelloudHelper"

# Record pre-install Protected Audio setting to assert exact restoration on uninstall.
$hadProtectedAudio = $false
$origProtectedAudio = $null
if (Test-Path $audioKey) {
  $props = Get-ItemProperty -Path $audioKey -ErrorAction SilentlyContinue
  if ($null -ne $props -and $null -ne $props.PSObject.Properties["DisableProtectedAudioDG"]) {
    $hadProtectedAudio = $true
    $origProtectedAudio = $props.DisableProtectedAudioDG
  }
}

Write-Host "==> Checking Windows Audio service readiness"
$audioSvc = Get-Service -Name "Audiosrv" -ErrorAction SilentlyContinue
if ($audioSvc -and $audioSvc.Status -ne "Running") {
  Write-Host "Starting Audiosrv (startup type: $($audioSvc.StartType))..."
  if ($audioSvc.StartType -eq "Disabled") {
    Set-Service -Name "Audiosrv" -StartupType Manual
  }
  Start-Service -Name "Audiosrv"
}

Write-Host "==> Running silent install: $InstallerExe /S"
$installProc = Start-Process -FilePath $InstallerExe -ArgumentList "/S" -Wait -PassThru
if ($installProc.ExitCode -ne 0) {
  throw "Silent NSIS installer failed with exit code $($installProc.ExitCode)"
}

Write-Host "==> Verifying installed files"
$requiredFiles = @(
  "yelloud.exe",
  "yelloud_apo.dll",
  "yelloud-helper.exe",
  "uninstall.exe",
  "licenses\LICENSE.txt",
  "licenses\Libraries.txt"
)
foreach ($rel in $requiredFiles) {
  $full = Join-Path $installDir $rel
  if (-not (Test-Path -LiteralPath $full)) {
    throw "Missing installed file: $full"
  }
}
$creditsSize = (Get-Item -LiteralPath (Join-Path $installDir "licenses\Libraries.txt")).Length
if ($creditsSize -lt 1024) {
  throw "licenses\Libraries.txt looks unexpectedly small ($creditsSize bytes)"
}

Write-Host "==> Verifying yelloud-helper status JSON"
$helperExe = Join-Path $installDir "yelloud-helper.exe"
$statusRaw = & $helperExe status 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) {
  throw "yelloud-helper status failed (exit $LASTEXITCODE):`n$statusRaw"
}
Write-Host $statusRaw
$status = $statusRaw | ConvertFrom-Json

$expectedDll = Join-Path $installDir "yelloud_apo.dll"
if (-not $status.dll -or ($status.dll.ToLowerInvariant() -ne $expectedDll.ToLowerInvariant())) {
  throw "Registered APO DLL mismatch: got '$($status.dll)', expected '$expectedDll'"
}
if (-not $status.effects_allowed) {
  throw "Expected effects_allowed=true after install"
}
if (-not $status.helper_running) {
  throw "Expected helper_running=true after install"
}

Write-Host "==> Verifying APO COM registration and shared state"
if (-not (Test-Path $clsidKey)) {
  throw "APO CLSID key missing after install: $clsidKey"
}
if (-not (Test-Path -LiteralPath $shmPath)) {
  throw "Shared state file missing after install: $shmPath"
}
$magic = [System.IO.File]::ReadAllBytes($shmPath)[0..3]
# SHM_MAGIC = 0x594C_4431 ("YLD1") in little-endian => 0x31, 0x44, 0x4C, 0x59
if ($magic[0] -ne 0x31 -or $magic[1] -ne 0x44 -or $magic[2] -ne 0x4C -or $magic[3] -ne 0x59) {
  throw "Invalid state.shm magic bytes: $($magic -join ',')"
}

Write-Host "==> Running silent uninstall"
$uninstaller = Join-Path $installDir "uninstall.exe"
$uninstallProc = Start-Process -FilePath $uninstaller -ArgumentList "/S" -Wait -PassThru
if ($uninstallProc.ExitCode -ne 0) {
  throw "Silent NSIS uninstaller failed with exit code $($uninstallProc.ExitCode)"
}

# NSIS copies uninstall.exe to %TEMP% and executes asynchronously after the wrapper exits.
$deadline = (Get-Date).AddSeconds(60)
while ((Get-Date) -lt $deadline) {
  $exeExists = Test-Path -LiteralPath (Join-Path $installDir "yelloud.exe")
  $svcExists = $null -ne (Get-Service -Name $serviceName -ErrorAction SilentlyContinue)
  if (-not $exeExists -and -not $svcExists) {
    break
  }
  Start-Sleep -Milliseconds 500
}

Write-Host "==> Verifying clean post-uninstall state"
if (Test-Path -LiteralPath (Join-Path $installDir "yelloud.exe")) {
  throw "yelloud.exe still present after uninstall"
}
if ($null -ne (Get-Service -Name $serviceName -ErrorAction SilentlyContinue)) {
  throw "$serviceName service still exists after uninstall"
}
if (Test-Path $clsidKey) {
  throw "APO CLSID key was not removed on uninstall: $clsidKey"
}
if (Test-Path -LiteralPath $shmPath) {
  throw "Shared state file was not removed on uninstall: $shmPath"
}

$afterProps = Get-ItemProperty -Path $audioKey -ErrorAction SilentlyContinue
$afterHas = ($null -ne $afterProps -and $null -ne $afterProps.PSObject.Properties["DisableProtectedAudioDG"])
if ($hadProtectedAudio) {
  if (-not $afterHas -or $afterProps.DisableProtectedAudioDG -ne $origProtectedAudio) {
    throw "DisableProtectedAudioDG not restored (expected $origProtectedAudio, got $($afterProps.DisableProtectedAudioDG))"
  }
} else {
  if ($afterHas) {
    throw "DisableProtectedAudioDG was left behind after uninstall (value=$($afterProps.DisableProtectedAudioDG))"
  }
}

Write-Host "NSIS INSTALLER E2E PASSED"
