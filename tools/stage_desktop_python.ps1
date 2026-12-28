param(
    [string]$Destination = "",
    [string]$CacheDirectory = ""
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$resourcesRoot = [IO.Path]::GetFullPath((Join-Path $repo "desktop\src-tauri\resources"))
if (-not $Destination) {
    $Destination = Join-Path $resourcesRoot "python"
}
if (-not $CacheDirectory) {
    $CacheDirectory = Join-Path $repo "runtime\desktop-python-cache"
}
$target = [IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')
$resourcePrefix = $resourcesRoot.TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
if (-not $target.StartsWith($resourcePrefix, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Refusing to stage Python outside $resourcesRoot"
}

$cache = [IO.Path]::GetFullPath($CacheDirectory)
New-Item -ItemType Directory -Force -Path $cache | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
$build = Join-Path $cache ("stage-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $build | Out-Null

# Python 3.12 retains audioop, which the listener uses for PCM signal levels.
# Wheels are unpacked at build time; pip and user site packages are not shipped.
$artifacts = @(
    @{
        Name = "python-3.12.10-embed-amd64.zip"
        Url = "https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip"
        Sha256 = "4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3"
        Destination = ""
    },
    @{
        Name = "sounddevice-0.5.6-py3-none-win_amd64.whl"
        Url = "https://files.pythonhosted.org/packages/8d/3e/cbc593c31a5f0d817b3fe97e64aa8461bd0f55cb07b67ce1b776296ae336/sounddevice-0.5.6-py3-none-win_amd64.whl"
        Sha256 = "7f4162f514f007b0bf25a3ccfed3f1705bc2ec311888a90232729eec4f57a4f4"
        Destination = "Lib\site-packages"
    },
    @{
        Name = "cffi-1.17.1-cp312-cp312-win_amd64.whl"
        Url = "https://files.pythonhosted.org/packages/50/b9/db34c4755a7bd1cb2d1603ac3863f22bcecbd1ba29e5ee841a4bc510b294/cffi-1.17.1-cp312-cp312-win_amd64.whl"
        Sha256 = "51392eae71afec0d0c8fb1a53b204dbb3bcabcb3c9b807eedf3e1e6ccf2de903"
        Destination = "Lib\site-packages"
    },
    @{
        Name = "pycparser-2.23-py3-none-any.whl"
        Url = "https://files.pythonhosted.org/packages/a0/e3/59cd50310fc9b59512193629e1984c1f95e5c8ae6e5d8c69532ccc65a7fe/pycparser-2.23-py3-none-any.whl"
        Sha256 = "e5c6e8d3fbad53479cab09ac03729e0a9faf2bee3db8208a550daf5af81a5934"
        Destination = "Lib\site-packages"
    }
)

Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($artifact in $artifacts) {
    $archive = Join-Path $cache $artifact.Name
    if (-not (Test-Path -LiteralPath $archive)) {
        # Reuse pip's download cache from a previous development run.
        $wheelCache = Join-Path (Join-Path $cache "wheels") $artifact.Name
        if (Test-Path -LiteralPath $wheelCache) {
            Copy-Item -LiteralPath $wheelCache -Destination $archive
        } else {
            Invoke-WebRequest -UseBasicParsing -Uri $artifact.Url -OutFile $archive
        }
    }
    $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($actual -ne $artifact.Sha256) {
        throw "SHA-256 mismatch for $($artifact.Name); remove the cached file and retry"
    }
    $unpackTo = if ($artifact.Destination) {
        Join-Path $build $artifact.Destination
    } else {
        $build
    }
    New-Item -ItemType Directory -Force -Path $unpackTo | Out-Null
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $unpackTo)
}

# Keep the interpreter independent of PYTHONPATH, installed Python versions,
# registry paths, and user packages. The listener is launched by absolute path.
@"
python312.zip
.
Lib\site-packages
"@ | Set-Content -LiteralPath (Join-Path $build "python312._pth") -Encoding Ascii

$python = Join-Path $build "python.exe"
& $python -B -c "import audioop, cffi, pycparser, sounddevice, ssl, http.client, msvcrt; print('Python runtime imports OK')"
if ($LASTEXITCODE -ne 0) {
    throw "The staged Python runtime failed its import check"
}

@{
    python = "3.12.10"
    architecture = "win_amd64"
    packages = @("sounddevice==0.5.6", "cffi==1.17.1", "pycparser==2.23")
    artifacts = @($artifacts | ForEach-Object {
        @{ file = $_.Name; sha256 = $_.Sha256; source = $_.Url }
    })
} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $build "AURALIS-PYTHON.json") -Encoding UTF8

# Both paths were resolved and confined before any recursive filesystem action.
if (Test-Path -LiteralPath $target) {
    if ((Get-Item -LiteralPath $target).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing to replace a linked Python staging directory"
    }
    Remove-Item -LiteralPath $target -Recurse -Force
}
Move-Item -LiteralPath $build -Destination $target
$files = @(Get-ChildItem -LiteralPath $target -Recurse -File)
$bytes = ($files | Measure-Object -Property Length -Sum).Sum
Write-Output ("Staged Python 3.12.10 x64: {0} ({1} files, {2:N1} MiB)" -f $target, $files.Count, ($bytes / 1MB))
