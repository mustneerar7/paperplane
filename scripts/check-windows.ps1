# Checks that a Windows build starts on a PC that has nothing else installed:
#
#     scripts\check-windows.ps1 target\release\paperplane.exe
#
# It reads which libraries the app needs, then starts the app twice in a throwaway folder and
# closes it. CI and the Release workflow run it.
param([Parameter(Mandatory)][string]$App)
$ErrorActionPreference = 'Stop'
$App = (Resolve-Path $App).Path

function Fail([string]$Reason) {
    Write-Output "::error::$Reason"
    if ($log -and (Test-Path $log)) { Get-Content $log }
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
    $process = Start-Process $App -NoNewWindow -PassThru
    # .NET only keeps the exit code of a process whose handle was read.
    $null = $process.Handle
    $process
}

# GitHub's computers have Microsoft's C runtime, so the app would start there even if it needs it.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * `
    -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -Last 1
$libraries = @(& $dumpbin /nologo /dependents $App |
    Select-String -Pattern '^\s+(\S+\.dll)\s*$' |
    ForEach-Object { $_.Matches[0].Groups[1].Value })
Write-Output "It needs: $libraries"
if ($libraries -notcontains 'KERNEL32.dll') { Fail 'Could not read which libraries the app needs.' }
$missing = @($libraries -match '^(vcruntime|msvcp)')
if ($missing) { Fail "A clean PC does not have $missing." }

$env:PAPERPLANE_HOME = Join-Path ([IO.Path]::GetTempPath()) "paperplane-$PID"
$log = Join-Path $env:PAPERPLANE_HOME 'logs' 'paperplane.log'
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

    $null = $first.CloseMainWindow()
    if (-not $first.WaitForExit(20000)) { Fail 'The app did not end when its window was closed.' }
    if ($first.ExitCode -ne 0) { Fail "The app ended with code $($first.ExitCode) when closed." }
} finally {
    if (-not $first.HasExited) { $first.Kill() }
}
if (Select-String -Quiet -CaseSensitive -Pattern '\bERROR\b' $log) { Fail 'The app logged an error.' }
Write-Output 'It starts, stays the only copy, and ends when its window is closed.'
