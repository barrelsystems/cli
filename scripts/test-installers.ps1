$ErrorActionPreference = 'Stop'
$assets = $env:BARREL_TEST_ASSETS
$installed = Join-Path $env:BARREL_INSTALL_DIR 'barrel.exe'
$installer = Join-Path $assets 'barrel-cli-installer.ps1'

function Invoke-WebRequest {
    param($Uri, $OutFile, [switch]$UseBasicParsing, $TimeoutSec)

    if ($Uri -notlike 'https://github.com/barrelsystems/cli/releases/download/*') {
        throw 'Unexpected download URL'
    }

    switch ($env:BARREL_TEST_MODE) {
        'missing' { throw 'HTTP 404' }
        'interrupted' {
            Set-Content -LiteralPath $OutFile -Value 'incomplete'
            throw 'Interrupted download'
        }
        'corrupt' { Copy-Item -LiteralPath (Join-Path $env:TEMP 'corrupt.zip') -Destination $OutFile }
        default {
            $archive = Join-Path $env:BARREL_TEST_ASSETS 'barrel-cli-x86_64-pc-windows-msvc.zip'
            Copy-Item -LiteralPath $archive -Destination $OutFile
        }
    }
}

& $installer
$version = & $installed --version

if ($LASTEXITCODE -ne 0 -or $version -ne "barrel $env:BARREL_TEST_VERSION") {
    throw 'Unexpected installed version'
}

& $installed --help

if ($LASTEXITCODE -ne 0) { throw 'Installed executable failed' }

$originalHash = (Get-FileHash -LiteralPath $installed).Hash
& $installer

if ((Get-FileHash -LiteralPath $installed).Hash -ne $originalHash) {
    throw 'Reinstallation changed the executable identity'
}

# Denying delete-sharing models a running executable that Windows cannot replace.
$locked = [IO.File]::Open($installed, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
$failure = $null

try {
    try { & $installer } catch { $failure = $_ }
} finally {
    $locked.Dispose()
}

if (-not $failure -or (Get-FileHash -LiteralPath $installed).Hash -ne $originalHash) {
    throw 'Locked executable was not preserved'
}

$payload = Join-Path $env:TEMP 'payload'
$corruptArchive = Join-Path $env:TEMP 'corrupt.zip'
$null = New-Item -ItemType Directory -Path $payload
Set-Content -LiteralPath (Join-Path $payload 'barrel.exe') -Value 'modified'
Compress-Archive -Path (Join-Path $payload 'barrel.exe') -DestinationPath $corruptArchive

foreach ($mode in @('missing', 'interrupted', 'corrupt')) {
    $env:BARREL_TEST_MODE = $mode
    $failure = $null

    try { & $installer } catch { $failure = $_ }

    if (-not $failure) { throw "Installer accepted $mode download" }

    if ($mode -eq 'corrupt' -and $failure -notmatch 'checksum mismatch') {
        throw "Unexpected verification failure: $failure"
    }

    if ((Get-FileHash -LiteralPath $installed).Hash -ne $originalHash) {
        throw 'Failed installation modified the existing executable'
    }

    $remaining = @(Get-ChildItem -LiteralPath $env:TEMP -Directory | Where-Object Name -ne 'payload')

    if ($remaining.Count -ne 0) { throw 'Installer left temporary directories' }
}

$env:BARREL_TEST_MODE = 'valid'
function Get-FileHash { throw 'Hash service failed' }
$failure = $null

try { & $installer } catch { $failure = $_ }

if (-not $failure -or $failure -notmatch 'Hash service failed') {
    throw 'Installer did not stop on hash-read failure'
}

Remove-Item Function:\Get-FileHash

if ((Get-FileHash -LiteralPath $installed).Hash -ne $originalHash) {
    throw 'Hash-read failure modified the existing executable'
}

Write-Host 'Standalone installer success and failure checks passed'
