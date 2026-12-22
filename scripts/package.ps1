# Construit les fichiers de release dans dist\ :
#   openAMP-<version>-setup.exe    installeur (Inno Setup 6)
#   openAMP-<version>-portable.zip l'exe seul, sans installation
# Le runtime C est lié en statique : l'exe tourne sans redistribuable Visual C++.
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --release -p openamp-app --target-dir target\dist
    if ($LASTEXITCODE) { throw "cargo build a échoué" }
    $exe = Join-Path $root 'target\dist\release\openamp-app.exe'

    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null

    $stage = Join-Path $root 'target\dist\portable\openAMP'
    if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item $exe (Join-Path $stage 'openAMP.exe')
    Copy-Item LICENSE (Join-Path $stage 'LICENSE.txt')
    $mic = New-Item -ItemType Directory (Join-Path $stage 'pilote-micro')
    Copy-Item drivers\unitramic\LICENSE.txt, drivers\unitramic\THIRD_PARTY_NOTICES.md $mic
    $zip = Join-Path $dist "openAMP-$version-portable.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Compress-Archive -Path $stage -DestinationPath $zip

    $iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw "Inno Setup 6 introuvable (https://jrsoftware.org/isdl.php)" }
    & $iscc /Q "/DAppVersion=$version" "/DExePath=$exe" installer\openamp.iss
    if ($LASTEXITCODE) { throw "ISCC a échoué" }

    Get-ChildItem $dist | ForEach-Object { "{0}  {1:N1} Mo" -f $_.Name, ($_.Length / 1MB) }
} finally { Pop-Location }
