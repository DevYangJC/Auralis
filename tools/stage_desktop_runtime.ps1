param(
    [string]$SourceRuntime = "",
    [string]$Destination = ""
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $SourceRuntime) {
    # Worktrees stage from the shared repository runtime at the common root.
    $candidateRoots = @()
    $cursor = $repo
    while ($cursor) {
        $candidateRoots += $cursor
        $cursor = Split-Path -Parent $cursor
    }
    foreach ($candidateRoot in $candidateRoots) {
        $candidate = Join-Path $candidateRoot "runtime\auralis-0.2.0-windows-x64"
        if (Test-Path -LiteralPath $candidate) {
            $SourceRuntime = $candidate
            break
        }
    }
    if (-not $SourceRuntime) {
        throw "No auralis runtime found above $repo; build auralis.exe or pass -SourceRuntime"
    }
}
if (-not $Destination) {
    $Destination = Join-Path $repo "desktop\src-tauri\resources\runtime"
}

$source = (Resolve-Path -LiteralPath $SourceRuntime).Path
$target = [IO.Path]::GetFullPath($Destination)
$allowedRoot = [IO.Path]::GetFullPath((Join-Path $repo "desktop\src-tauri\resources"))
if (-not $target.StartsWith($allowedRoot.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw "Refusing to stage outside $allowedRoot"
}
if (Test-Path -LiteralPath $target) {
    Remove-Item -LiteralPath $target -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $target | Out-Null
$keep = @(
    "auralis.exe",
    "assets",
    "defaults",
    "docs",
    "README.md",
    "README.zh-CN.md",
    "LICENSE",
    "LICENSE-FREEFALL.txt",
    "LICENSE-SAYHAND.txt",
    "THIRD-PARTY-LICENSES.txt",
    "CONTINUOUS-LISTEN.zh-CN.md"
)
foreach ($name in $keep) {
    $from = Join-Path $source $name
    if (-not (Test-Path -LiteralPath $from)) {
        continue
    }
    $to = Join-Path $target $name
    Copy-Item -LiteralPath $from -Destination $to -Recurse -Force
}
foreach ($dll in Get-ChildItem -LiteralPath $source -Filter "*.dll" -File) {
    Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $target $dll.Name) -Force
}

$listenerTarget = Join-Path $repo "desktop\src-tauri\resources\listener"
New-Item -ItemType Directory -Force -Path $listenerTarget | Out-Null
Copy-Item -LiteralPath (Join-Path $repo "tools\continuous_listen.py") `
    -Destination (Join-Path $listenerTarget "continuous_listen.py") -Force

$pythonTarget = Join-Path $repo "desktop\src-tauri\resources\python"
New-Item -ItemType Directory -Force -Path $pythonTarget | Out-Null

Write-Output "Staged desktop runtime:"
Write-Output "  engine: $(Join-Path $target 'auralis.exe')"
Write-Output "  listener: $(Join-Path $listenerTarget 'continuous_listen.py')"
Write-Output "  python: $pythonTarget"
