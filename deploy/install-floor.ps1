<#
.SYNOPSIS
Installs (or upgrades) the floor CLI on Windows.

.DESCRIPTION
Downloads floor.exe for x86_64 Windows (it also runs on Windows on Arm, emulated) from Floor's
packages (/packages/binaries/floor/, no sign-in needed), checks it against the version's
SHA256SUMS, puts it in %LOCALAPPDATA%\Programs\floor and adds that folder to your user PATH.
floord serves this script at /install.ps1:

  irm https://usefloor.dev/install.ps1 | iex
  $env:FLOOR_VERSION = '0.2.0'; irm https://usefloor.dev/install.ps1 | iex

Options also come from the environment: FLOOR_VERSION, FLOOR_INSTALL_DIR,
FLOOR_NO_MODIFY_PATH (any value) and FLOOR_URL (the Floor to download from).

.PARAMETER Version
e.g. 0.2.0, or a beta such as 0.8.0-beta.1 (from GitHub). Default: the newest that isn't a beta.

.PARAMETER Dir
Where floor.exe goes. Default: %LOCALAPPDATA%\Programs\floor.

.PARAMETER From
Install from a folder holding a version's files (the zip and SHA256SUMS) instead of Floor.

.PARAMETER NoModifyPath
Leave the user PATH alone.
#>
[CmdletBinding()]
param(
    [string]$Version = $env:FLOOR_VERSION,
    [string]$Dir = $env:FLOOR_INSTALL_DIR,
    [string]$From,
    [switch]$NoModifyPath
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1's progress bar makes downloads many times slower.
$ProgressPreference = 'SilentlyContinue'

function Say([string]$Message) { Write-Host "floor-install: $Message" }

# Adds $Folder to the user's PATH in the registry, keeping it an expandable string (so entries
# such as %USERPROFILE%\bin keep working), then tells running programs the environment changed.
function Add-ToUserPath([string]$Folder, [string]$KeyName = 'Environment') {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($KeyName)
    try {
        $old = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $entries = @($old -split ';' | Where-Object { $_ -ne '' })
        $mine = $Folder.TrimEnd('\')
        foreach ($e in $entries) {
            if ([Environment]::ExpandEnvironmentVariables($e).TrimEnd('\') -ieq $mine) { return $false }
        }
        $key.SetValue('Path', (($entries + $Folder) -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
        $key.Close()
    }
    if ($KeyName -eq 'Environment') {
        # Setting any user variable through .NET broadcasts WM_SETTINGCHANGE.
        [Environment]::SetEnvironmentVariable('FLOOR_INSTALL_REFRESH', '1', 'User')
        [Environment]::SetEnvironmentVariable('FLOOR_INSTALL_REFRESH', $null, 'User')
    }
    return $true
}

if ($env:FLOOR_NO_MODIFY_PATH) { $NoModifyPath = [switch]$true }
if (-not $Dir) { $Dir = Join-Path $env:LOCALAPPDATA 'Programs\floor' }
$Version = ([string]$Version) -replace '^cli-', '' -replace '^v', ''
$Url = if ($env:FLOOR_URL) { $env:FLOOR_URL.TrimEnd('/') } else { 'https://app.usefloor.dev' }

$arch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
if ($arch -eq 'ARM64') {
    Say 'Windows on Arm: installing the x86_64 build, which runs emulated'
} elseif ($arch -ne 'AMD64') {
    throw "floor-install: no floor build for Windows on $arch"
}
$target = 'x86_64-pc-windows-msvc'

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("floor-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    if ($From) {
        if (-not (Test-Path (Join-Path $From 'SHA256SUMS'))) { throw "floor-install: $From has no SHA256SUMS" }
        if ($Version) {
            $archive = "floor-$Version-$target.zip"
        } else {
            $found = @(Get-ChildItem -Path $From -Filter "floor-*-$target.zip" | Sort-Object Name)
            if ($found.Count -eq 0) { throw "floor-install: $From has no floor zip for $target" }
            $archive = $found[-1].Name
            $Version = $archive.Substring(6, $archive.Length - 6 - "-$target.zip".Length)
        }
        if (-not (Test-Path (Join-Path $From $archive))) { throw "floor-install: $From has no $archive" }
        Copy-Item (Join-Path $From $archive), (Join-Path $From 'SHA256SUMS') $tmp
        Say "installing floor $Version ($target) from $From"
    } else {
        # Windows PowerShell 5.1 doesn't always offer TLS 1.2 by default.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $base = "$Url/packages/binaries/floor"
        if (-not $Version) {
            try { $Version = ([string](Invoke-RestMethod -UseBasicParsing -Uri "$base/latest")).Trim() }
            catch { throw "floor-install: can't reach $Url, or it has no floor CLI yet: $_" }
        }
        $archive = "floor-$Version-$target.zip"
        $files = "$base/$Version"
        # Betas are only on GitHub.
        if ($Version -like '*-beta.*') {
            $Url = 'https://github.com/alihussnainrb/floor'
            $files = "$Url/releases/download/cli-v$Version"
        }
        Say "downloading floor $Version ($target) from $Url"
        try { Invoke-WebRequest -UseBasicParsing -Uri "$files/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS') }
        catch { throw "floor-install: $Url has no floor ${Version}: $_" }
        try { Invoke-WebRequest -UseBasicParsing -Uri "$files/$archive" -OutFile (Join-Path $tmp $archive) }
        catch { throw "floor-install: floor $Version has no build for ${target}: $_" }
    }

    # Check the zip against the version's sums.
    $want = $null
    foreach ($line in Get-Content (Join-Path $tmp 'SHA256SUMS')) {
        $parts = $line.Trim() -split '\s+', 2
        if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $archive) { $want = $parts[0].ToLowerInvariant() }
    }
    if (-not $want) { throw "floor-install: SHA256SUMS doesn't list $archive" }
    $got = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp $archive)).Hash.ToLowerInvariant()
    if ($got -ne $want) { throw "floor-install: $archive doesn't match SHA256SUMS (got $got, want $want)" }

    $x = Join-Path $tmp 'x'
    Expand-Archive -Path (Join-Path $tmp $archive) -DestinationPath $x
    if (-not (Test-Path (Join-Path $x 'floor.exe'))) { throw "floor-install: $archive has no floor.exe in it" }

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $exe = Join-Path $Dir 'floor.exe'
    # A running floor.exe can't be overwritten, but it can be renamed out of the way.
    $old = Join-Path $Dir 'floor.exe.old'
    if (Test-Path $old) { Remove-Item -Force $old -ErrorAction SilentlyContinue }
    if (Test-Path $exe) { Move-Item -Force $exe $old }
    Copy-Item (Join-Path $x 'floor.exe') $exe
    if (Test-Path $old) { Remove-Item -Force $old -ErrorAction SilentlyContinue }

    $shown = try { (& $exe --version | Out-String).Trim() } catch { "floor $Version" }
    Say "installed $shown to $exe"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

$onPath = @($env:Path -split ';' | Where-Object { $_.TrimEnd('\') -ieq $Dir.TrimEnd('\') }).Count -gt 0
if ($NoModifyPath) {
    if (-not $onPath) { Say "$Dir isn't on your PATH; add it to use floor by name" }
} else {
    if (Add-ToUserPath $Dir) { Say "added $Dir to your user PATH; open a new terminal to use floor" }
    if (-not $onPath) { $env:Path = "$env:Path;$Dir" }
}
