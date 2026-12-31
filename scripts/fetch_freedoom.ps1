# PowerShell script to fetch and verify Freedoom v0.13.0 IWADs on Windows.
$ErrorActionPreference = "Stop"

$Version = "0.13.0"
$Tag = "v$Version"
$ZipName = "freedoom-$Version.zip"
$ChecksumName = "freedoom-$Version-CHECKSUM"
$BaseUrl = "https://github.com/freedoom/freedoom/releases/download/$Tag"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$OutDir = Join-Path $RepoRoot "assets\freedoom"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

if ((Test-Path (Join-Path $OutDir "freedoom1.wad")) -and (Test-Path (Join-Path $OutDir "freedoom2.wad"))) {
    Write-Host "Freedoom $Tag IWADs already present in $OutDir"
    exit 0
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("freedoom-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $ZipName
    $ChecksumPath = Join-Path $TmpDir $ChecksumName
    Write-Host "Downloading $ZipName..."
    Invoke-WebRequest -Uri "$BaseUrl/$ZipName" -OutFile $ZipPath
    Invoke-WebRequest -Uri "$BaseUrl/$ChecksumName" -OutFile $ChecksumPath

    $ExpectedLine = Get-Content $ChecksumPath | Where-Object { $_ -like "*($ZipName)*" -or $_ -match "$ZipName$" } | Select-Object -First 1
    if (-not $ExpectedLine) {
        throw "Could not locate $ZipName in $ChecksumName"
    }
    if ($ExpectedLine -match '=\s*([0-9a-fA-F]{40,64})') {
        $ExpectedHash = $Matches[1].ToLower()
    } else {
        $ExpectedHash = ($ExpectedLine -split '\s+')[0].ToLower()
    }
    $Algo = if ($ExpectedHash.Length -eq 40) { "SHA1" } else { "SHA256" }
    $ActualHash = (Get-FileHash -Path $ZipPath -Algorithm $Algo).Hash.ToLower()
    if ($ActualHash -ne $ExpectedHash) {
        throw "Checksum mismatch! Expected $ExpectedHash, got $ActualHash"
    }
    Write-Host "Checksum verified (${Algo}: $ActualHash)."

    $ExtractDir = Join-Path $TmpDir "extracted"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $Inner = Join-Path $ExtractDir "freedoom-$Version"
    Copy-Item (Join-Path $Inner "freedoom1.wad") $OutDir -Force
    Copy-Item (Join-Path $Inner "freedoom2.wad") $OutDir -Force
    Copy-Item (Join-Path $Inner "COPYING.txt") $OutDir -Force
    Write-Host "Extracted Freedoom IWADs into $OutDir"
}
finally {
    Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
