# Installe OpenHamp pour l'utilisateur courant (sans droits administrateur) :
# copie dans %LOCALAPPDATA%\Programs\OpenHamp, raccourcis Bureau et menu Démarrer.
# Lancer depuis la racine du dépôt :
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
# Ajouter -Build pour recompiler avant d'installer.

param([switch]$Build)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

if ($Build) {
    Push-Location $root
    cargo build --release -p openhamp-app
    Pop-Location
}

$exe = Join-Path $root 'target\release\openhamp-app.exe'
if (-not (Test-Path $exe)) {
    throw "Introuvable : $exe. Lance d'abord : cargo build --release -p openhamp-app"
}

$running = Get-Process -Name 'OpenHamp' -ErrorAction SilentlyContinue
if ($running) {
    throw "OpenHamp est ouvert : ferme-le avant de réinstaller."
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\OpenHamp'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item $exe (Join-Path $dest 'OpenHamp.exe') -Force
Copy-Item (Join-Path $root 'assets\openhamp.ico') (Join-Path $dest 'OpenHamp.ico') -Force
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $dest 'LICENSE.txt') -Force -ErrorAction SilentlyContinue

$shell = New-Object -ComObject WScript.Shell
$links = @(
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenHamp.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenHamp.lnk')
)
foreach ($path in $links) {
    $lnk = $shell.CreateShortcut($path)
    $lnk.TargetPath = Join-Path $dest 'OpenHamp.exe'
    $lnk.WorkingDirectory = $dest
    $lnk.IconLocation = (Join-Path $dest 'OpenHamp.ico') + ',0'
    $lnk.Description = "OpenHamp : simulateur d'ampli guitare"
    $lnk.Save()
    Write-Host "Raccourci : $path"
}

Write-Host "OpenHamp installé dans $dest"
