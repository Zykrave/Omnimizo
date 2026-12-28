param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [Parameter(Mandatory = $true)]
    [string]$ExePath,

    [string]$ReadmePath = "README.md",
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be strict semver (X.Y.Z), got: $Version"
}

$version4 = "$Version.0"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$exeFull = (Resolve-Path $ExePath).Path
$readmeFull = (Resolve-Path $ReadmePath).Path
$outFull = [System.IO.Path]::GetFullPath($OutDir)

New-Item -ItemType Directory -Force -Path $outFull | Out-Null

# 1. Portable staging directory
$portableDir = Join-Path $outFull "omnimizo-windows-x64"
if (Test-Path $portableDir) {
    Remove-Item -Recurse -Force $portableDir
}
New-Item -ItemType Directory -Force -Path $portableDir | Out-Null
Copy-Item $exeFull (Join-Path $portableDir "omnimizo.exe")
Copy-Item $readmeFull (Join-Path $portableDir "README.md")

$zipPath = Join-Path $outFull "omnimizo-$Version-windows-x64.zip"
if (Test-Path $zipPath) {
    Remove-Item -Force $zipPath
}
Compress-Archive -Path (Join-Path $portableDir "*") -DestinationPath $zipPath

# 2. MSI installer (WiX v5, per-user, no administrator rights required)
$wxsPath = Join-Path $repoRoot "packaging\wix\omnimizo.wxs"
$msiPath = Join-Path $outFull "omnimizo-$Version-windows-x64.msi"
if (Test-Path $msiPath) {
    Remove-Item -Force $msiPath
}
Write-Host "Building MSI: $msiPath"
& wix build $wxsPath `
    -arch x64 `
    -d "Version=$Version" `
    -d "StageDir=$portableDir" `
    -o $msiPath
if ($LASTEXITCODE -ne 0) {
    throw "wix build failed with exit code $LASTEXITCODE"
}

# 3. MSIX package (unsigned; see docs/SIGNING.md)
function New-OmnimizoPng {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][int]$Size
    )
    Add-Type -AssemblyName System.Drawing
    $bmp = New-Object System.Drawing.Bitmap($Size, $Size)
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $bg = [System.Drawing.Color]::FromArgb(255, 23, 23, 28)       # #17171C
        $accent = [System.Drawing.Color]::FromArgb(255, 240, 128, 112) # #F08070
        $graphics.Clear($bg)

        $pad = [int][Math]::Round($Size * 0.18)
        $outer = $Size - ($pad * 2)
        $ringWidth = [Math]::Max(2, [int][Math]::Round($Size * 0.14))
        $pen = New-Object System.Drawing.Pen($accent, $ringWidth)
        try {
            $graphics.DrawEllipse($pen, $pad, $pad, $outer, $outer)
        } finally {
            $pen.Dispose()
        }

        $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bmp.Dispose()
    }
}

$msixStage = Join-Path $outFull "msix-stage"
if (Test-Path $msixStage) {
    Remove-Item -Recurse -Force $msixStage
}
$assetsDir = Join-Path $msixStage "Assets"
New-Item -ItemType Directory -Force -Path $assetsDir | Out-Null
Copy-Item $exeFull (Join-Path $msixStage "omnimizo.exe")

$manifestTemplate = Get-Content -Raw (Join-Path $repoRoot "packaging\msix\AppxManifest.xml")
$manifestContent = $manifestTemplate.Replace("__VERSION_4__", $version4)
[System.IO.File]::WriteAllText(
    (Join-Path $msixStage "AppxManifest.xml"),
    $manifestContent,
    (New-Object System.Text.UTF8Encoding($false))
)

New-OmnimizoPng -Path (Join-Path $assetsDir "Square44x44Logo.png") -Size 44
New-OmnimizoPng -Path (Join-Path $assetsDir "Square150x150Logo.png") -Size 150
New-OmnimizoPng -Path (Join-Path $assetsDir "StoreLogo.png") -Size 50

$makeappx = Get-ChildItem -Path "C:\Program Files (x86)\Windows Kits\10\bin" -Filter "makeappx.exe" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\makeappx\.exe$' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1

if (-not $makeappx) {
    throw "makeappx.exe (Windows SDK x64) was not found on this machine"
}

$msixPath = Join-Path $outFull "omnimizo-$Version-windows-x64.msix"
if (Test-Path $msixPath) {
    Remove-Item -Force $msixPath
}
Write-Host "Building MSIX with $($makeappx.FullName): $msixPath"
& $makeappx.FullName pack /d $msixStage /p $msixPath /o
if ($LASTEXITCODE -ne 0) {
    throw "makeappx pack failed with exit code $LASTEXITCODE"
}

Remove-Item -Recurse -Force $msixStage

Write-Host "Packaging complete:"
Get-Item $zipPath, $msiPath, $msixPath | Select-Object Name, Length
