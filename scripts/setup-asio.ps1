# Installe le SDK ASIO de Steinberg dans third_party/asio_sdk (non versionné).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$dest = Join-Path $root 'third_party\asio_sdk'

if (-not (Test-Path (Join-Path $dest 'common\asio.h'))) {
    $work = Join-Path $env:TEMP ("openhamp_asio_" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $work, $dest | Out-Null
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest 'https://www.steinberg.net/asiosdk' -OutFile "$work\sdk.zip"
    Expand-Archive "$work\sdk.zip" "$work\sdk"
    $inner = Get-ChildItem "$work\sdk" -Recurse -Filter asio.h | Select-Object -First 1
    Copy-Item (Join-Path $inner.Directory.Parent.FullName '*') $dest -Recurse -Force
    Remove-Item $work -Recurse -Force
}

# Le SDK inclut ses en-tetes depuis sa racine ("host/...", "common/..."), que
# asio-sys n'ajoute pas aux chemins d'inclusion. Ces relais evitent de le modifier.
$relays = @{
    'host\host\pc\asiolist.h'   = '../../pc/asiolist.h'
    'host\host\asiodrivers.h'   = '../asiodrivers.h'
    'host\common\iasiodrv.h'    = '../../common/iasiodrv.h'
    'host\common\combase.h'     = '../../common/combase.h'
}
foreach ($r in $relays.GetEnumerator()) {
    $file = Join-Path $dest $r.Key
    New-Item -ItemType Directory -Force (Split-Path $file -Parent) | Out-Null
    Set-Content $file "#include `"$($r.Value)`"" -Encoding ascii
}
Write-Host "SDK ASIO pret : $dest"

# bindgen doit connaitre les en-tetes C++ de Visual Studio et du SDK Windows.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'Outils C++ de Visual Studio introuvables.' }
$msvc = Get-ChildItem "$vs\VC\Tools\MSVC" | Sort-Object Name | Select-Object -Last 1
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\Include" | Sort-Object Name | Select-Object -Last 1
$llvm = "$env:ProgramFiles\LLVM\bin"
if (-not (Test-Path "$llvm\libclang.dll")) { throw 'LLVM manque : winget install LLVM.LLVM' }
$includes = @("$($msvc.FullName)\include") + ('ucrt', 'shared', 'um' | ForEach-Object { "$($kit.FullName)\$_" })
$clangArgs = ($includes | ForEach-Object { '-isystem "' + ($_ -replace '\\', '/') + '"' }) -join ' '

$config = @"
# Genere par scripts/setup-asio.ps1, propre a cette machine.
[env]
LIBCLANG_PATH = '$llvm'
CPAL_ASIO_DIR = '$dest'
BINDGEN_EXTRA_CLANG_ARGS = '$clangArgs'
"@
New-Item -ItemType Directory -Force (Join-Path $root '.cargo') | Out-Null
[IO.File]::WriteAllText((Join-Path $root '.cargo\config.toml'), $config)
Write-Host 'Configuration ecrite dans .cargo/config.toml'
