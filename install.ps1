# workwrapped installer: irm https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.ps1 | iex
#
# Env overrides:
#   $env:WORKWRAPPED_VERSION      tag to install (default: latest release), e.g. v0.2.0
#   $env:WORKWRAPPED_INSTALL_DIR  where to put the binary (default: %LOCALAPPDATA%\Programs\workwrapped)
#   $env:WORKWRAPPED_DOWNLOAD_BASE  mirror URL holding the release assets (default: GitHub Releases)
#   $env:WORKWRAPPED_NO_MODIFY_PATH  set to anything to leave the user PATH alone
# Release assets (see .github/workflows/release.yml): workwrapped-<rust-target>.exe + .sha256
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'jagritvats/workwrapped'
$version = if ($env:WORKWRAPPED_VERSION) { $env:WORKWRAPPED_VERSION } else { 'latest' }
$installDir = if ($env:WORKWRAPPED_INSTALL_DIR) { $env:WORKWRAPPED_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\workwrapped' }

# The machine's native architecture. $env:PROCESSOR_ARCHITECTURE alone lies inside an
# emulated (x64-on-ARM64 or 32-bit) PowerShell, so prefer the system-wide value.
$arch = $null
try {
    $arch = (Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' -Name PROCESSOR_ARCHITECTURE -ErrorAction Stop).PROCESSOR_ARCHITECTURE
} catch { }
if (-not $arch) { $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE } }
$asset = switch ($arch.ToUpper()) {
    'AMD64' { 'workwrapped-x86_64-pc-windows-msvc.exe' }
    'ARM64' { 'workwrapped-aarch64-pc-windows-msvc.exe' }
    default { throw "workwrapped: unsupported architecture '$arch' (build from source: cargo install --git https://github.com/$repo)" }
}
$base = if ($env:WORKWRAPPED_DOWNLOAD_BASE) {
    $env:WORKWRAPPED_DOWNLOAD_BASE.TrimEnd('/')
} elseif ($version -eq 'latest') {
    "https://github.com/$repo/releases/latest/download"
} else {
    "https://github.com/$repo/releases/download/$version"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("workwrapped-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $exe = Join-Path $tmp 'workwrapped.exe'
    Write-Host "  downloading $asset ($version)"
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile $exe

    $sumFile = Join-Path $tmp 'sum.sha256'
    $haveSum = $true
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset.sha256" -OutFile $sumFile
    } catch {
        $haveSum = $false
        Write-Host '  (no checksum published; skipping check)'
    }
    if ($haveSum) {
        $expected = ((Get-Content $sumFile -Raw).Trim() -split '\s+')[0].ToLower()
        $actual = (Get-FileHash -Algorithm SHA256 $exe).Hash.ToLower()
        if ($expected -ne $actual) { throw "workwrapped: checksum mismatch for $asset" }
        Write-Host '  checksum ok'
    }

    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    $dest = Join-Path $installDir 'workwrapped.exe'
    Move-Item -Force $exe $dest
    Write-Host "  installed $dest"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = if ($userPath) { $userPath -split ';' } else { @() }
    if ($env:WORKWRAPPED_NO_MODIFY_PATH) {
        Write-Host "  (WORKWRAPPED_NO_MODIFY_PATH set; not touching your PATH)"
    } elseif ($parts -notcontains $installDir) {
        $newPath = if ($userPath) { "$userPath;$installDir" } else { $installDir }
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        Write-Host "  added $installDir to your user PATH (open a new terminal to pick it up)"
    }
    if (($env:Path -split ';') -notcontains $installDir) { $env:Path = "$env:Path;$installDir" }

    Write-Host ''
    Write-Host '  now just run:  workwrapped'
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
