# Install Cubiq, the voxel engine, on Windows from a GitHub release.
#
#   irm https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.ps1 | iex
#
# With options, download it first:
#
#   irm https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.ps1 -OutFile install.ps1
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Version v0.2.0
#
# Each GitHub release also carries this script as an asset.
#
# Options:
#   -Version <tag>    install this release (default: newest, prereleases included)
#   -NoModifyPath     do not add the Cubiq bin folder to your user PATH
#   -Uninstall        remove the install folder and the PATH entry
#
# Environment:
#   VOXEL_VERSION     same as -Version
#   VOXEL_HOME        install folder (default: %USERPROFILE%\.voxel)
#
# Safe to run again: it replaces the installed binary and docs, and adds the
# PATH entry only once.
param(
    [string]$Version = $env:VOXEL_VERSION,
    [switch]$NoModifyPath,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest is slow with the progress bar
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = 'Rffsilva/Cubiq-Engine'
$Platform = 'windows-x86_64'

# throw, not exit: run through `iex`, exit would close the PowerShell window.
function Fail([string]$msg) {
    throw "cubiq install: error: $msg"
}

$VoxelHome = if ($env:VOXEL_HOME) { $env:VOXEL_HOME } else { Join-Path $env:USERPROFILE '.voxel' }
$VoxelHome = [IO.Path]::GetFullPath($VoxelHome).TrimEnd('\')
if ($VoxelHome -eq $env:USERPROFILE.TrimEnd('\') -or $VoxelHome.Length -le 3) {
    Fail 'VOXEL_HOME must be its own folder, not a drive or your home folder'
}
$BinDir = Join-Path $VoxelHome 'bin'

function Get-UserPath { [Environment]::GetEnvironmentVariable('Path', 'User') }
function Set-UserPath([string]$p) { [Environment]::SetEnvironmentVariable('Path', $p, 'User') }
function Split-PathList([string]$p) { if ($p) { $p.Split(';') | Where-Object { $_ -ne '' } } else { @() } }

if ($Uninstall) {
    if (Test-Path $VoxelHome) {
        if ((Test-Path (Join-Path $VoxelHome 'VERSION')) -or (Test-Path (Join-Path $BinDir 'cubiq.exe')) -or (Test-Path (Join-Path $BinDir 'voxel.exe'))) {
            Remove-Item -Recurse -Force $VoxelHome
            Write-Host "Removed $VoxelHome"
        } else {
            Fail "$VoxelHome does not look like a cubiq install (no VERSION or bin\cubiq.exe); not removing it"
        }
    } else {
        Write-Host "Nothing installed at $VoxelHome"
    }
    $entries = @(Split-PathList (Get-UserPath))
    if ($entries -contains $BinDir) {
        Set-UserPath (($entries | Where-Object { $_ -ne $BinDir }) -join ';')
        Write-Host "Removed $BinDir from your user PATH"
    }
    Write-Host 'Your games (for example in %USERPROFILE%\VoxelGames or your project folders) were not touched.'
    return
}

if (-not [Environment]::Is64BitOperatingSystem) {
    Fail 'the prebuilt Windows engine is 64-bit (x86_64); this Windows is 32-bit'
}
$arch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
if ($arch -eq 'ARM64') {
    Write-Host 'Note: this is a Windows on ARM PC; the x86_64 engine runs under emulation (slower).' -ForegroundColor Yellow
}

# Version: -Version, then VOXEL_VERSION, then the newest release (prereleases
# too) that already has its files. A release gets its files about 40 minutes
# after it is published, so the newest one may still be empty: skip it.
if (-not $Version) {
    $api = "https://api.github.com/repos/$Repo/releases?per_page=5"
    try {
        $rels = @(Invoke-RestMethod -Uri $api -Headers @{ 'User-Agent' = 'cubiq-installer' })
    } catch {
        Fail "could not ask GitHub for the newest release ($api). Pass -Version v0.2.0 to choose one."
    }
    if ($rels.Count -eq 0) { Fail "no releases found for $Repo yet. Pass -Version to choose one." }
    foreach ($rel in $rels) {
        $names = @($rel.assets | ForEach-Object { $_.name })
        if (($names -contains 'SHA256SUMS') -and ($names -contains "cubiq-$($rel.tag_name)-$Platform.zip")) {
            $Version = $rel.tag_name
            break
        }
        Write-Host "Release $($rel.tag_name) has no $Platform files yet; trying an older one."
    }
    if (-not $Version) { Fail "none of the newest releases of $Repo has $Platform files yet. Pass -Version to choose one." }
}
if (-not $Version.StartsWith('v')) { $Version = "v$Version" }

$base = if ($env:VOXEL_RELEASE_BASE) { $env:VOXEL_RELEASE_BASE.TrimEnd('/') } else { "https://github.com/$Repo/releases/download" }
$name = "cubiq-$Version-$Platform"
$archive = "$name.zip"

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("cubiq-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Installing Cubiq $Version for $Platform into $VoxelHome"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$Version/$archive" -OutFile (Join-Path $tmp $archive)
    } catch {
        Fail "download failed: $base/$Version/$archive (does release $Version exist, and does it have a Windows build?)"
    }
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$Version/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')
    } catch {
        Fail "download failed: $base/$Version/SHA256SUMS"
    }

    $expected = $null
    foreach ($line in Get-Content (Join-Path $tmp 'SHA256SUMS')) {
        $parts = $line -split '\s+', 2
        if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $archive) { $expected = $parts[0].ToLower(); break }
    }
    if (-not $expected) { Fail "SHA256SUMS has no line for $archive" }
    $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $tmp $archive)).Hash.ToLower()
    if ($expected -ne $actual) {
        Fail "checksum mismatch for $archive (expected $expected, got $actual). Nothing was installed."
    }
    Write-Host 'Checksum OK'

    $x = Join-Path $tmp 'x'
    Expand-Archive -Path (Join-Path $tmp $archive) -DestinationPath $x
    $src = Join-Path $x $name
    if (-not (Test-Path (Join-Path $src 'bin\cubiq.exe'))) { Fail "archive does not contain $name\bin\cubiq.exe" }
    # Files from the internet are marked; the engine then trips SmartScreen.
    try { Get-ChildItem -Recurse -File $src | Unblock-File } catch { }

    # Move into place: new copies sit beside the old ones, then swap.
    New-Item -ItemType Directory -Force -Path $VoxelHome | Out-Null
    foreach ($d in 'bin.new', 'docs.new') {
        $p = Join-Path $VoxelHome $d
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
    }
    Move-Item (Join-Path $src 'bin') (Join-Path $VoxelHome 'bin.new')
    # The old command name keeps working: voxel.exe is a hard link to
    # cubiq.exe (no extra space), or a copy where links are not allowed.
    $newBin = Join-Path $VoxelHome 'bin.new'
    try {
        New-Item -ItemType HardLink -Path (Join-Path $newBin 'voxel.exe') -Target (Join-Path $newBin 'cubiq.exe') -ErrorAction Stop | Out-Null
    } catch {
        Copy-Item (Join-Path $newBin 'cubiq.exe') (Join-Path $newBin 'voxel.exe')
    }
    if (Test-Path (Join-Path $src 'docs')) {
        Move-Item (Join-Path $src 'docs') (Join-Path $VoxelHome 'docs.new')
    } else {
        New-Item -ItemType Directory -Path (Join-Path $VoxelHome 'docs.new') | Out-Null
    }
    foreach ($f in 'README.md', 'LICENSE', 'LICENSE.md', 'LICENSE.txt', 'LICENSE-MIT', 'LICENSE-APACHE') {
        if (Test-Path (Join-Path $src $f)) { Copy-Item (Join-Path $src $f) (Join-Path $VoxelHome 'docs.new') }
    }
    foreach ($d in 'bin', 'docs') {
        $p = Join-Path $VoxelHome $d
        if (Test-Path $p) {
            try { Remove-Item -Recurse -Force $p } catch { Fail "cannot replace $p (is cubiq.exe or voxel.exe still running? Close it and try again)" }
        }
        Move-Item (Join-Path $VoxelHome "$d.new") $p
    }
    Set-Content -Path (Join-Path $VoxelHome 'VERSION') -Value $Version
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

# PATH (user, not system: no admin rights needed).
if (-not $NoModifyPath) {
    $entries = @(Split-PathList (Get-UserPath))
    if ($entries -notcontains $BinDir) {
        Set-UserPath ((@($BinDir) + $entries) -join ';')
        Write-Host "Added $BinDir to your user PATH"
    }
}

Write-Host ''
& (Join-Path $BinDir 'cubiq.exe') --version
if ($LASTEXITCODE -ne 0) { Fail "the installed binary did not run: $BinDir\cubiq.exe --version" }

Write-Host ''
Write-Host 'Done. Next steps:'
if (-not (@(Split-PathList $env:Path) -contains $BinDir)) {
    Write-Host '  - Open a new terminal (PowerShell or Windows Terminal) so PATH is updated'
}
Write-Host '  - cubiq new my-game'
Write-Host '  - cd my-game'
Write-Host "  - Start Claude Code there (run: claude). It reads the .mcp.json that"
Write-Host "    'cubiq new' wrote, so it can build the game with the voxel tools."
Write-Host "  Docs: $VoxelHome\docs (START_HERE.md, agent-guide.md, scripting.md)"
if ($NoModifyPath) {
    Write-Host ''
    Write-Host "  PATH was not changed (-NoModifyPath). Add $BinDir to PATH yourself."
}
