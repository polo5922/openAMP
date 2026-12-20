# Installe openAMP pour l'utilisateur courant (sans droits administrateur) :
# copie dans %LOCALAPPDATA%\Programs\openAMP, raccourcis Bureau et menu Démarrer.
# Lancer depuis la racine du dépôt :
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
# Ajouter -Build pour recompiler avant d'installer.

param([switch]$Build)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

if ($Build) {
    Push-Location $root
    cargo build --release -p openamp-app
    Pop-Location
}

$exe = Join-Path $root 'target\release\openamp-app.exe'
if (-not (Test-Path $exe)) {
    throw "Introuvable : $exe. Lance d'abord : cargo build --release -p openamp-app"
}

$running = Get-Process -Name 'openAMP', 'OpenHamp' -ErrorAction SilentlyContinue
if ($running) {
    throw "openAMP est ouvert : ferme-le avant de réinstaller."
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\openAMP'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item $exe (Join-Path $dest 'openAMP.exe') -Force
Copy-Item (Join-Path $root 'assets\openamp.ico') (Join-Path $dest 'openAMP.ico') -Force
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $dest 'LICENSE.txt') -Force -ErrorAction SilentlyContinue

$shell = New-Object -ComObject WScript.Shell
$links = @(
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'openAMP.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'openAMP.lnk')
)
foreach ($path in $links) {
    $lnk = $shell.CreateShortcut($path)
    $lnk.TargetPath = Join-Path $dest 'openAMP.exe'
    $lnk.WorkingDirectory = $dest
    $lnk.IconLocation = (Join-Path $dest 'openAMP.ico') + ',0'
    $lnk.Description = "openAMP : simulateur d'ampli guitare"
    $lnk.Save()
    Write-Host "Raccourci : $path"
}

# Ancien nom (OpenHamp) : retire ses raccourcis et sa copie installée.
$oldLinks = @(
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenHamp.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenHamp.lnk')
)
foreach ($path in $oldLinks) { Remove-Item $path -ErrorAction SilentlyContinue }
$oldDir = Join-Path $env:LOCALAPPDATA 'Programs\OpenHamp'
foreach ($f in 'OpenHamp.exe', 'OpenHamp.ico', 'LICENSE.txt') { Remove-Item (Join-Path $oldDir $f) -ErrorAction SilentlyContinue }
Remove-Item $oldDir -ErrorAction SilentlyContinue

Write-Host "openAMP installé dans $dest"
