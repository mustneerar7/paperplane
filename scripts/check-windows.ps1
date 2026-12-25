#Requires -Version 7.4
# Checks a Windows installer on a PC that does not have Paperplane, such as GitHub's:
#
#     scripts\check-windows.ps1 dist\Paperplane-0.1.120-x86_64-setup.exe
#
# It installs the app, checks that it needs nothing else, starts it twice and closes it. Then it
# updates it the way the app does, and uninstalls it.
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
$Installer = (Resolve-Path $Installer).Path
$folder = Join-Path $env:LOCALAPPDATA 'Programs' 'Paperplane'
$app = Join-Path $folder 'Paperplane.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Paperplane.lnk'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Paperplane'
$data = Join-Path $env:LOCALAPPDATA 'paperplane'
$log = Join-Path $data 'Paperplane' 'data' 'logs' 'paperplane.log'

# It uninstalls the app at the end, and starts it with the user's own data.
if ((Test-Path $folder) -or (Test-Path $data)) { throw 'This PC already has Paperplane.' }

function Fail([string]$Reason) {
    Write-Output "::error::$Reason"
    if (Test-Path $log) { Get-Content $log }
    exit 1
}

function Wait-Until([int]$Seconds, [scriptblock]$Done) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Done)) {
        if ((Get-Date) -gt $deadline) { return $false }
        Start-Sleep -Milliseconds 200
    }
    $true
}

function Start-App {
    $process = Start-Process $app -PassThru
    # .NET only keeps the exit code of a process whose handle was read.
    $null = $process.Handle
    $process
}

function Install { (Start-Process $Installer '/S' -Wait -PassThru).ExitCode }

$code = Install
if ($code -ne 0) { Fail "The installer ended with code $code." }
foreach ($path in $app, $shortcut, $entry) {
    if (-not (Test-Path $path)) { Fail "The installer did not make $path." }
}
$version = (Get-Item $app).VersionInfo.ProductVersion
if ((Get-ItemProperty $entry).DisplayVersion -ne $version) { Fail 'Windows lists another version.' }

# GitHub's computers have Microsoft's C runtime, so the app would start there even if it needs it.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * `
    -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -Last 1
$about = & $dumpbin /nologo /headers /dependents $app
$libraries = @($about | Select-String -Pattern '^\s+(\S+\.dll)\s*$' |
    ForEach-Object { $_.Matches[0].Groups[1].Value })
Write-Output "It needs: $libraries"
if ($libraries -notcontains 'KERNEL32.dll') { Fail 'Could not read which libraries the app needs.' }
$missing = @($libraries -match '^(vcruntime|msvcp)')
if ($missing) { Fail "A clean PC does not have $missing." }
if (-not ($about -match 'subsystem \(Windows GUI\)')) { Fail 'The app opens a console.' }

$first = Start-App
try {
    $opened = Wait-Until 60 {
        $first.Refresh()
        $first.HasExited -or $first.MainWindowTitle -eq 'Paperplane'
    }
    if ($first.HasExited) { Fail "The app ended with code $($first.ExitCode) instead of starting." }
    if (-not $opened) { Fail 'The app did not open its window.' }

    $second = Start-App
    if (-not $second.WaitForExit(20000)) {
        $second.Kill()
        Fail 'A second copy kept running beside the first.'
    }
    if ($second.ExitCode -ne 0) { Fail "The second copy ended with code $($second.ExitCode)." }
    $first.Refresh()
    if ($first.HasExited) { Fail 'The first copy ended when a second one started.' }

    if ((Install) -eq 0) { Fail 'The installer did not notice that the app is open.' }

    # The app starts the installer like this just before it quits.
    # A replaced file keeps its dates, but not its id.
    $old = fsutil file queryFileID $app
    $update = Start-Process $Installer '/S', '/UPDATE', '/RELAUNCH' -PassThru
    $null = $update.Handle
    Start-Sleep -Seconds 7
    if ($update.HasExited) { Fail 'The update did not wait for the app to close.' }

    $null = $first.CloseMainWindow()
    if (-not $first.WaitForExit(20000)) { Fail 'The app did not end when its window was closed.' }
    if ($first.ExitCode -ne 0) { Fail "The app ended with code $($first.ExitCode) when closed." }
} finally {
    if (-not $first.HasExited) { $first.Kill() }
}

if (-not $update.WaitForExit(60000)) { Fail 'The update did not end.' }
if ($update.ExitCode -ne 0) { Fail "The update ended with code $($update.ExitCode)." }
if ((fsutil file queryFileID $app) -eq $old) { Fail 'The update did not replace the app.' }
$opened = Wait-Until 60 {
    $script:new = Get-Process Paperplane -ErrorAction Ignore |
        Where-Object MainWindowTitle -eq 'Paperplane'
    $null -ne $script:new
}
if (-not $opened) { Fail 'The new version did not open after the update.' }
$null = $new.CloseMainWindow()
if (-not $new.WaitForExit(20000)) { $new.Kill(); Fail 'The new version did not close.' }
if (Select-String -Quiet -CaseSensitive -Pattern '\bERROR\b' $log) { Fail 'The app logged an error.' }

# The uninstaller goes on in a copy of itself, so waiting for the process is not enough.
Start-Process (Join-Path $folder 'Uninstall.exe') '/S' -Wait
$removed = Wait-Until 30 { -not ((Test-Path $folder) -or (Test-Path $shortcut) -or (Test-Path $entry)) }
if (-not $removed) {
    $left = @($folder, $shortcut, $entry | Where-Object { Test-Path $_ }) +
        @(Get-ChildItem $folder -ErrorAction Ignore | ForEach-Object Name)
    Fail "The uninstaller left $($left -join ', ')."
}
if (-not (Test-Path (Join-Path $data 'Paperplane' 'data' 'paperplane.db'))) {
    Fail 'The uninstaller deleted the mail.'
}
Write-Output 'It installs, starts, stays the only copy, updates, reopens, and uninstalls without its mail.'
