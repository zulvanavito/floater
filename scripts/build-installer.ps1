param(
    [string]$Tag = "",
    [string]$OutputDir = "dist",
    [ValidateSet("all", "nsis", "msi")]
    [string]$Target = "all",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoTomlPath = Join-Path $repoRoot "Cargo.toml"
$nsiPath = Join-Path $repoRoot "installer\floater.nsi"
$wxsPath = Join-Path $repoRoot "installer\floater.wxs"
$exePath = Join-Path $repoRoot "target\release\floater.exe"

if (-not (Test-Path $cargoTomlPath)) {
    Write-Error "Cargo.toml not found at $cargoTomlPath"
    exit 1
}

$cargoContent = Get-Content -Raw -Path $cargoTomlPath
if ($cargoContent -match '(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"') {
    $packageVersion = $Matches[1]
} else {
    Write-Error "Failed to parse [package] version from $cargoTomlPath"
    exit 1
}

$appVersion = $packageVersion
if (-not [string]::IsNullOrWhiteSpace($Tag) -and $Tag -match '^v(\d+\.\d+\.\d+.*)$') {
    $appVersion = $Matches[1]
}

if ($appVersion -match '^(\d+\.\d+\.\d+)') {
    $msiVersion = $Matches[1]
} else {
    Write-Error "Failed to extract numeric Major.Minor.Patch version from '$appVersion'"
    exit 1
}
$viVersion = "$msiVersion.0"

$fileTag = if (-not [string]::IsNullOrWhiteSpace($Tag)) {
    $Tag
} else {
    "v$appVersion"
}

if (-not $SkipBuild) {
    Push-Location $repoRoot
    try {
        Write-Host "Building release executable..."
        & cargo build --release
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path $exePath)) {
    Write-Error "Release executable not found at $exePath. Run 'cargo build --release' first or omit -SkipBuild."
    exit 1
}

function Find-MakeNsis {
    $cmd = Get-Command makensis -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }

    $candidates = @(
        "C:\Program Files (x86)\NSIS\makensis.exe",
        "C:\Program Files\NSIS\makensis.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\NSIS\makensis.exe"),
        (Join-Path $env:LOCALAPPDATA "tauri\NSIS\makensis.exe")
    )
    foreach ($candidate in $candidates) {
        if (-not [string]::IsNullOrWhiteSpace($candidate) -and (Test-Path $candidate)) {
            return $candidate
        }
    }
    return $null
}

function Find-WixBinDir {
    $candleCmd = Get-Command candle -ErrorAction SilentlyContinue
    $lightCmd = Get-Command light -ErrorAction SilentlyContinue
    if ($candleCmd -and $lightCmd) {
        return Split-Path -Parent $candleCmd.Source
    }

    $candidateDirs = @()
    if (-not [string]::IsNullOrWhiteSpace($env:WIX)) {
        $candidateDirs += (Join-Path $env:WIX "bin")
        $candidateDirs += $env:WIX
    }
    $candidateDirs += @(
        "C:\Program Files (x86)\WiX Toolset v3.14\bin",
        "C:\Program Files (x86)\WiX Toolset v3.11\bin",
        (Join-Path $env:LOCALAPPDATA "Programs\WiX Toolset v3.14")
    )
    foreach ($dir in $candidateDirs) {
        if (-not [string]::IsNullOrWhiteSpace($dir) -and
            (Test-Path (Join-Path $dir "candle.exe")) -and
            (Test-Path (Join-Path $dir "light.exe"))) {
            return $dir
        }
    }
    return $null
}

$resolvedInputOutDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir
} else {
    Join-Path $repoRoot $OutputDir
}
New-Item -ItemType Directory -Force -Path $resolvedInputOutDir | Out-Null
$resolvedOutDir = (Resolve-Path $resolvedInputOutDir).Path

if ($Target -eq "all" -or $Target -eq "nsis") {
    $makensis = Find-MakeNsis
    if (-not $makensis) {
        Write-Error "NSIS compiler (makensis.exe) was not found. Install NSIS via 'winget install --id NSIS.NSIS -e' and retry."
        exit 1
    }

    $nsisOut = Join-Path $resolvedOutDir "floater-$fileTag-windows-x64-setup.exe"
    Write-Host "Compiling NSIS installer with $makensis..."
    & $makensis `
        "/DAPP_VERSION=$appVersion" `
        "/DAPP_VI_VERSION=$viVersion" `
        "/DAPP_EXE_PATH=$exePath" `
        "/DOUTPUT_FILE=$nsisOut" `
        $nsiPath
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
    if (-not (Test-Path $nsisOut)) {
        Write-Error "Expected NSIS installer output not found at $nsisOut"
        exit 1
    }

    $nsisInfo = Get-Item $nsisOut
    $nsisSha256 = (Get-FileHash -Algorithm SHA256 $nsisOut).Hash.ToLowerInvariant()
    Write-Host "NSIS installer created: $($nsisInfo.FullName)"
    Write-Host "Size: $($nsisInfo.Length) bytes"
    Write-Host "SHA-256: $nsisSha256"
}

if ($Target -eq "all" -or $Target -eq "msi") {
    $wixBin = Find-WixBinDir
    if (-not $wixBin) {
        Write-Error "WiX Toolset v3 (candle.exe / light.exe) was not found. Extract wix314-binaries.zip to '$env:LOCALAPPDATA\Programs\WiX Toolset v3.14' and retry."
        exit 1
    }

    $candle = Join-Path $wixBin "candle.exe"
    $light = Join-Path $wixBin "light.exe"
    $wixWorkDir = Join-Path $repoRoot "target\wix"
    New-Item -ItemType Directory -Force -Path $wixWorkDir | Out-Null
    $wixObj = Join-Path $wixWorkDir "floater.wixobj"
    $msiOut = Join-Path $resolvedOutDir "floater-$fileTag-windows-x64.msi"

    Write-Host "Compiling WiX object with $candle..."
    & $candle `
        -nologo `
        -arch x64 `
        -ext WixUIExtension `
        -ext WixUtilExtension `
        "-dProductVersion=$msiVersion" `
        "-dExePath=$exePath" `
        "-dRepoRoot=$repoRoot" `
        -out $wixObj `
        $wxsPath
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    Write-Host "Linking MSI installer with $light..."
    & $light `
        -nologo `
        -spdb `
        -ext WixUIExtension `
        -ext WixUtilExtension `
        -sice:ICE91 `
        -out $msiOut `
        $wixObj
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
    if (-not (Test-Path $msiOut)) {
        Write-Error "Expected MSI installer output not found at $msiOut"
        exit 1
    }

    $msiInfo = Get-Item $msiOut
    $msiSha256 = (Get-FileHash -Algorithm SHA256 $msiOut).Hash.ToLowerInvariant()
    Write-Host "MSI installer created: $($msiInfo.FullName)"
    Write-Host "Size: $($msiInfo.Length) bytes"
    Write-Host "SHA-256: $msiSha256"
}
