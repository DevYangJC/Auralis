[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$RustTarget = "",
    [string]$OutputDirectory = "",
    [string]$Python = "",
    [string]$PythonCache = "",
    [switch]$SkipInstall,
    [switch]$SkipEngineBuild
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$tauriConfigPath = Join-Path $repo "desktop\src-tauri\tauri.conf.json"
$tauriConfig = Get-Content -LiteralPath $tauriConfigPath -Raw | ConvertFrom-Json

if (-not $Version) {
    $Version = [string]$tauriConfig.version
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must use MAJOR.MINOR.PATCH: $Version"
}
if ([string]$tauriConfig.version -ne $Version) {
    throw "Requested version $Version does not match desktop/src-tauri/tauri.conf.json version $($tauriConfig.version)"
}
if ($RustTarget -and $RustTarget -notin @("x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu")) {
    throw "Unsupported Rust target: $RustTarget"
}

if (-not $Python) {
    if ($env:AURALIS_PYTHON) {
        $Python = $env:AURALIS_PYTHON
    } else {
        $pythonCommand = Get-Command python -ErrorAction SilentlyContinue
        if (-not $pythonCommand) {
            $pythonCommand = Get-Command python3 -ErrorAction SilentlyContinue
        }
        if (-not $pythonCommand) {
            throw "Python is required to generate third-party notices"
        }
        $Python = $pythonCommand.Source
    }
}
$Python = (Resolve-Path -LiteralPath $Python).Path

$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargoCommand) {
    throw "Cargo is not available on PATH"
}
$pnpmCommand = Get-Command pnpm -ErrorAction SilentlyContinue
if (-not $pnpmCommand) {
    throw "pnpm is not available on PATH"
}

function Invoke-Native {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [Parameter(Mandatory = $true)][string]$WorkingDirectory
    )

    Push-Location -LiteralPath $WorkingDirectory
    try {
        & $FilePath @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "$FilePath exited with code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

$engineArgs = @("build", "--release", "--locked")
if ($RustTarget) {
    $engineArgs += @("--target", $RustTarget)
}
if (-not $SkipEngineBuild) {
    Write-Output "Building the Auralis engine..."
    Invoke-Native -FilePath $cargoCommand.Source -Arguments $engineArgs -WorkingDirectory $repo
}

$engineDirectory = if ($RustTarget) {
    Join-Path $repo "target\$RustTarget\release"
} else {
    Join-Path $repo "target\release"
}
$engine = Join-Path $engineDirectory "auralis.exe"
if (-not (Test-Path -LiteralPath $engine -PathType Leaf)) {
    throw "The release engine was not found: $engine"
}

# Build a clean, explicit allowlist runtime. Local settings, prompts, logs,
# backups and .env files are never copied into an installer.
$stageRoot = Join-Path $repo "runtime\release-stage"
$sourceRuntime = Join-Path $stageRoot "auralis-$Version-windows-x64"
if (Test-Path -LiteralPath $sourceRuntime) {
    Remove-Item -LiteralPath $sourceRuntime -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $sourceRuntime | Out-Null
Copy-Item -LiteralPath $engine -Destination (Join-Path $sourceRuntime "auralis.exe") -Force
foreach ($dll in Get-ChildItem -LiteralPath $engineDirectory -Filter "*.dll" -File) {
    Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $sourceRuntime $dll.Name) -Force
}
foreach ($name in @("assets", "defaults", "docs")) {
    Copy-Item -LiteralPath (Join-Path $repo $name) -Destination (Join-Path $sourceRuntime $name) -Recurse -Force
}
foreach ($name in @(
    "README.md",
    "README.zh-CN.md",
    "LICENSE",
    "LICENSE-FREEFALL.txt",
    "LICENSE-SAYHAND.txt",
    "CONTINUOUS-LISTEN.zh-CN.md"
)) {
    Copy-Item -LiteralPath (Join-Path $repo $name) -Destination (Join-Path $sourceRuntime $name) -Force
}

$notices = Join-Path $sourceRuntime "THIRD-PARTY-LICENSES.txt"
Write-Output "Generating third-party license notices..."
& $Python (Join-Path $repo "tools\third_party.py") $notices
if ($LASTEXITCODE -ne 0) {
    throw "third_party.py exited with code $LASTEXITCODE"
}
if (-not (Test-Path -LiteralPath $notices -PathType Leaf) -or (Get-Item -LiteralPath $notices).Length -lt 1024) {
    throw "The third-party license notice was not generated correctly"
}

Write-Output "Staging the engine and listener resources..."
& (Join-Path $repo "tools\stage_desktop_runtime.ps1") -SourceRuntime $sourceRuntime

$pythonStageArgs = @{}
if ($PythonCache) {
    $pythonStageArgs.CacheDirectory = $PythonCache
}
Write-Output "Staging the pinned Python listener runtime..."
& (Join-Path $repo "tools\stage_desktop_python.ps1") @pythonStageArgs

$resources = Join-Path $repo "desktop\src-tauri\resources"
$required = @(
    (Join-Path $resources "runtime\auralis.exe"),
    (Join-Path $resources "runtime\defaults\settings.toml"),
    (Join-Path $resources "runtime\THIRD-PARTY-LICENSES.txt"),
    (Join-Path $resources "listener\continuous_listen.py"),
    (Join-Path $resources "python\python.exe")
)
foreach ($path in $required) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Required installer resource is missing: $path"
    }
}

$forbidden = @(Get-ChildItem -LiteralPath $resources -Recurse -Force -File | Where-Object {
    $_.Name -ieq ".env" -or
    $_.Name -like ".env.*" -or
    $_.Name -ieq "chatgpt.dat" -or
    $_.Extension -in @(".key", ".pem")
})
$stagedRuntime = Join-Path $resources "runtime"
$forbidden += @(Get-ChildItem -LiteralPath $stagedRuntime -Force | Where-Object {
    $_.Name -in @("settings.toml", "logs", "backups", "prompts")
})
if ($forbidden) {
    $paths = ($forbidden | ForEach-Object { $_.FullName }) -join [Environment]::NewLine
    throw "Refusing to package local user data or secrets:$([Environment]::NewLine)$paths"
}

if (-not $SkipInstall -or -not (Test-Path -LiteralPath (Join-Path $repo "desktop\node_modules"))) {
    Write-Output "Installing locked desktop dependencies..."
    Invoke-Native -FilePath $pnpmCommand.Source `
        -Arguments @("install", "--frozen-lockfile", "--dir", (Join-Path $repo "desktop")) `
        -WorkingDirectory $repo
}

$tauriArgs = @("exec", "tauri", "build")
if ($RustTarget) {
    $tauriArgs += @("--target", $RustTarget)
}
Write-Output "Building the Tauri NSIS installer..."
Invoke-Native -FilePath $pnpmCommand.Source -Arguments $tauriArgs -WorkingDirectory (Join-Path $repo "desktop")

$installerCandidates = @()
$targetParent = Join-Path $repo "desktop\src-tauri\target"
$releaseRoots = if ($RustTarget) {
    @(
        (Join-Path $targetParent "$RustTarget\release"),
        (Join-Path $repo "target\$RustTarget\release")
    )
} else {
    @(
        (Join-Path $targetParent "release"),
        (Join-Path $repo "target\release"),
        (Join-Path $repo "target\desktop\release")
    )
}
foreach ($root in $releaseRoots) {
    $nsis = Join-Path $root "bundle\nsis"
    if (Test-Path -LiteralPath $nsis -PathType Container) {
        $installerCandidates += Get-ChildItem -LiteralPath $nsis -Filter "*-setup.exe" -File
    }
}
$expectedName = "Auralis_${Version}_x64-setup.exe"
$installer = $installerCandidates |
    Where-Object { $_.Name -eq $expectedName } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $installer) {
    $found = ($installerCandidates | ForEach-Object { $_.FullName }) -join [Environment]::NewLine
    throw "The expected installer $expectedName was not produced. Found: $found"
}
if ($installer.Length -lt 10MB) {
    throw "The installer is unexpectedly small: $($installer.Length) bytes"
}
if ($installer.VersionInfo.ProductVersion.Trim() -ne $Version) {
    throw "The installer product version $($installer.VersionInfo.ProductVersion) does not match $Version"
}

if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path $repo "runtime\release"
}
$output = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force -Path $output | Out-Null
$artifact = Join-Path $output "Auralis-Setup-$Version-x64.exe"
Copy-Item -LiteralPath $installer.FullName -Destination $artifact -Force

$hash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
$checksumFile = Join-Path $output "SHA256SUMS.txt"
Set-Content -LiteralPath $checksumFile -Value "$hash  $(Split-Path -Leaf $artifact)" -Encoding Ascii

Write-Output ""
Write-Output "Auralis installer ready:"
Write-Output "  file: $(Split-Path -Leaf $artifact)"
Write-Output "  path: $artifact"
Write-Output "  size: $((Get-Item -LiteralPath $artifact).Length) bytes"
Write-Output "  sha256: $hash"
Write-Output "  checksums: $checksumFile"

if ($env:GITHUB_OUTPUT) {
    Add-Content -LiteralPath $env:GITHUB_OUTPUT -Encoding Utf8 -Value @(
        "installer=$artifact",
        "checksums=$checksumFile",
        "asset_name=$(Split-Path -Leaf $artifact)",
        "sha256=$hash"
    )
}
