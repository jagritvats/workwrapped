# workwrapped installer: irm https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.ps1 | iex
#
# Env overrides:
#   $env:WORKWRAPPED_VERSION      tag to install (default: latest release), e.g. v0.2.1 or 0.2.1
#   $env:WORKWRAPPED_INSTALL_DIR  where to put the binary (default: %LOCALAPPDATA%\Programs\workwrapped)
#   $env:WORKWRAPPED_DOWNLOAD_BASE  mirror URL holding the release assets (default: GitHub Releases)
#   $env:WORKWRAPPED_NO_MODIFY_PATH  set to anything to leave the user PATH alone
#   $env:WORKWRAPPED_SKIP_CHECKSUM   set to 1 to install even if no checksum can be fetched
# Release assets (see .github/workflows/release.yml): workwrapped-<rust-target>.exe + .sha256
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'jagritvats/workwrapped'
$version = if ($env:WORKWRAPPED_VERSION) { $env:WORKWRAPPED_VERSION.Trim() } else { 'latest' }
if ($version -ne 'latest' -and -not $version.StartsWith('v')) { $version = "v$version" }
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
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
if (-not $env:WORKWRAPPED_DOWNLOAD_BASE -and $version -eq 'latest') {
    # Pin the tag up front so the binary and its checksum come from the same release.
    try {
        $r = Invoke-WebRequest -UseBasicParsing -Method Head -TimeoutSec 30 -Uri "https://github.com/$repo/releases/latest"
        $final = if ($r.BaseResponse.ResponseUri) { $r.BaseResponse.ResponseUri } else { $r.BaseResponse.RequestMessage.RequestUri }
        if ("$final" -match '/releases/tag/([^/?#]+)$') { $version = $Matches[1] }
    } catch { }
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
    Invoke-WebRequest -UseBasicParsing -TimeoutSec 300 -Uri "$base/$asset" -OutFile $exe

    # Fail closed: the per-binary .sha256, else the combined SHA256SUMS.txt, else abort.
    $expected = $null
    $sumFile = Join-Path $tmp 'sum.sha256'
    try {
        Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 -Uri "$base/$asset.sha256" -OutFile $sumFile
        $expected = ((Get-Content $sumFile -Raw).Trim() -split '\s+')[0]
    } catch {
        try {
            $sumsFile = Join-Path $tmp 'SHA256SUMS.txt'
            Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 -Uri "$base/SHA256SUMS.txt" -OutFile $sumsFile
            foreach ($line in Get-Content $sumsFile) {
                $f = $line.Trim() -split '\s+'
                if ($f.Count -ge 2 -and $f[1].TrimStart('*') -eq $asset) { $expected = $f[0]; break }
            }
        } catch { }
    }
    if ($expected) {
        $actual = (Get-FileHash -Algorithm SHA256 $exe).Hash.ToLower()
        if ($expected.ToLower() -ne $actual) { throw "workwrapped: checksum mismatch for $asset" }
        Write-Host '  checksum ok'
    } elseif ($env:WORKWRAPPED_SKIP_CHECKSUM -eq '1') {
        Write-Host "  (no checksum found for $asset; WORKWRAPPED_SKIP_CHECKSUM=1, installing unverified)"
    } else {
        throw "workwrapped: couldn't fetch a checksum for $asset (tried $asset.sha256 and SHA256SUMS.txt); set `$env:WORKWRAPPED_SKIP_CHECKSUM=1 to install anyway"
    }

    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    $dest = Join-Path $installDir 'workwrapped.exe'
    Move-Item -Force $exe $dest
    Write-Host "  installed $dest ($version)"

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
