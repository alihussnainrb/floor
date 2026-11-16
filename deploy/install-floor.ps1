<#
.SYNOPSIS
Installs (or upgrades) the floor CLI on Windows from Floor's GitHub releases.

.DESCRIPTION
Downloads floor.exe for x86_64 Windows (it also runs on Windows on Arm, emulated), checks it
against the release's SHA256SUMS, puts it in %LOCALAPPDATA%\Programs\floor and adds that folder
to your user PATH.

The repo is private, so it signs in to GitHub with $env:GH_TOKEN, $env:GITHUB_TOKEN or
`gh auth token` (any token that can read the repo's contents).

  .\install-floor.ps1                      # the latest release
  .\install-floor.ps1 -Version 0.2.0       # that one (also to go back to it)
  gh api repos/inlights3/floor/contents/deploy/install-floor.ps1 -H "Accept: application/vnd.github.raw" | Out-String | Invoke-Expression

Options also come from the environment: FLOOR_VERSION, FLOOR_INSTALL_DIR, FLOOR_REPO and
FLOOR_NO_MODIFY_PATH (any value).

.PARAMETER Version
e.g. 0.2.0 or cli-v0.2.0. Default: the newest release (prereleases only by name).

.PARAMETER Dir
Where floor.exe goes. Default: %LOCALAPPDATA%\Programs\floor.

.PARAMETER Repo
The GitHub repo with the releases. Default: inlights3/floor.

.PARAMETER From
Install from a folder holding a release's files (the zip and SHA256SUMS) instead of GitHub.

.PARAMETER NoModifyPath
Leave the user PATH alone.
#>
[CmdletBinding()]
param(
    [string]$Version = $env:FLOOR_VERSION,
    [string]$Dir = $env:FLOOR_INSTALL_DIR,
    [string]$Repo = $env:FLOOR_REPO,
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
if (-not $Repo) { $Repo = 'inlights3/floor' }
if (-not $Dir) { $Dir = Join-Path $env:LOCALAPPDATA 'Programs\floor' }
$Version = ([string]$Version) -replace '^cli-', '' -replace '^v', ''
$Api = if ($env:FLOOR_GITHUB_API) { $env:FLOOR_GITHUB_API.TrimEnd('/') } else { 'https://api.github.com' }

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
        # GitHub wants TLS 1.2, which Windows PowerShell 5.1 doesn't always offer by default.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

        $token = if ($env:GH_TOKEN) { $env:GH_TOKEN } elseif ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } else { $null }
        if (-not $token -and (Get-Command gh -ErrorAction SilentlyContinue)) {
            try { $token = (& gh auth token 2>$null | Out-String).Trim() } catch { $token = $null }
        }
        if (-not $token) { Say 'no GitHub token (GH_TOKEN, GITHUB_TOKEN or gh auth login); trying without one' }

        function Get-Headers([string]$Accept) {
            $h = @{ 'Accept' = $Accept; 'X-GitHub-Api-Version' = '2022-11-28' }
            if ($token) { $h['Authorization'] = "Bearer $token" }
            return $h
        }
        function Get-Api([string]$Path) {
            Invoke-RestMethod -UseBasicParsing -Uri "$Api/repos/$Repo/$Path" -Headers (Get-Headers 'application/vnd.github+json')
        }

        if ($Version) {
            $candidates = @($Version)
        } else {
            try { $refs = @(Get-Api 'git/matching-refs/tags/cli-v') }
            catch { throw "floor-install: can't list $Repo's tags (is the token allowed to read the repo?): $_" }
            # Newest first; a version with a dash is a prerelease.
            $candidates = @($refs | ForEach-Object { $_.ref -replace '^refs/tags/cli-v', '' } |
                Where-Object { $_ -match '^\d+\.\d+\.\d+$' } |
                Sort-Object { [version]$_ } -Descending | Select-Object -First 3)
            if ($candidates.Count -eq 0) { throw "floor-install: $Repo has no floor CLI releases yet" }
        }

        # A tag can be there before its release has finished building, so fall back to the one before.
        $archive = $null
        foreach ($v in $candidates) {
            $release = $null
            try { $release = Get-Api "releases/tags/cli-v$v" } catch { $release = $null }
            if ($release) {
                $zip = @($release.assets | Where-Object { $_.name -eq "floor-$v-$target.zip" })
                $sums = @($release.assets | Where-Object { $_.name -eq 'SHA256SUMS' })
                if ($zip.Count -eq 1 -and $sums.Count -eq 1) {
                    $Version = $v; $archive = $zip[0].name; break
                }
            }
            Say "cli-v$v has no $target build yet"
        }
        if (-not $archive) { throw "floor-install: no release of $Repo has a floor build for $target" }

        Say "downloading floor $Version ($target) from $Repo"
        foreach ($asset in @($zip[0], $sums[0])) {
            # The API answers with a redirect to the file; the Authorization header isn't sent on.
            Invoke-WebRequest -UseBasicParsing -Uri $asset.url -Headers (Get-Headers 'application/octet-stream') `
                -OutFile (Join-Path $tmp $asset.name)
        }
    }

    # Check the zip against the release's sums.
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
