#Requires -Version 7.4
# Builds dist\Paperplane-<version>-x86_64-setup.exe, the Windows installer. The Google client comes
# from the environment. NSIS, which makes the installer, is downloaded into target\ once.
#
# -WithoutGoogle builds an app that needs a google-client.toml to sign in.
param([switch]$WithoutGoogle)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

if (-not $WithoutGoogle) {
    if ($env:PAPERPLANE_GOOGLE_CLIENT_ID -notlike '?*.apps.googleusercontent.com') {
        throw 'PAPERPLANE_GOOGLE_CLIENT_ID is missing or wrong; see .env.example'
    }
    if (-not $env:PAPERPLANE_GOOGLE_CLIENT_SECRET) {
        throw 'PAPERPLANE_GOOGLE_CLIENT_SECRET is missing; see .env.example'
    }
}

$nsis = 'target\nsis-3.13'
if (-not (Test-Path "$nsis\makensis.exe")) {
    $null = New-Item -ItemType Directory -Force target
    curl.exe -fsSL --retry 5 --retry-all-errors -o target\nsis.zip `
        https://downloads.sourceforge.net/project/nsis/NSIS%203/3.13/nsis-3.13.zip
    $hash = (Get-FileHash -Algorithm SHA256 target\nsis.zip).Hash
    if ($hash -ne 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8') {
        throw "The download of NSIS has the wrong hash: $hash"
    }
    Expand-Archive -Force target\nsis.zip target
}

cargo build --release --locked -p paperplane

$app = (Resolve-Path target\release\paperplane.exe).Path
$version = (Get-Item $app).VersionInfo.ProductVersion
$commits = git rev-list --count HEAD
if (-not $version.EndsWith(".$commits")) {
    throw "The app is version $version, but there are $commits commits."
}
$null = New-Item -ItemType Directory -Force dist
$installer = Join-Path (Resolve-Path dist).Path "Paperplane-$version-x86_64-setup.exe"
& "$nsis\makensis.exe" -V2 -WX "-DVERSION=$version" "-DAPP=$app" "-DOUT=$installer" `
    packaging\windows\installer.nsi
Write-Output "Built $installer"

# The installer's part of the feed. The Release workflow adds it to the one of the Mac app.
if ($env:PAPERPLANE_UPDATE_FEED) {
    $releases = "https://github.com/$env:GITHUB_REPOSITORY/releases"
    @{
        'windows-x86_64' = @{
            url = "$releases/download/v$version/$(Split-Path -Leaf $installer)"
            size = (Get-Item $installer).Length
            sha256 = (Get-FileHash -Algorithm SHA256 $installer).Hash.ToLower()
        }
    } | ConvertTo-Json | Set-Content dist\windows.json
}
