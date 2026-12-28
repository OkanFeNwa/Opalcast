# Compila l'app e l'installer. Risultato: dist\Opalcast-Setup.exe
$ErrorActionPreference = 'Stop'
$cli = '@tauri-apps/cli@2.13.1'
Set-Location $PSScriptRoot
Remove-Item src-tauri\target\release\bundle\nsis\*.exe -ErrorAction SilentlyContinue
npx.cmd --yes $cli build
if ($LASTEXITCODE) { throw "Compilazione dell'app non riuscita" }
$env:OPALCAST_PACCHETTO = (Get-Item src-tauri\target\release\bundle\nsis\*-setup.exe).FullName
Set-Location installer
npx.cmd --yes $cli build --no-bundle
if ($LASTEXITCODE) { throw "Compilazione dell'installer non riuscita" }
Set-Location ..
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item src-tauri\target\release\opalcast-setup.exe dist\Opalcast-Setup.exe
Get-Item dist\Opalcast-Setup.exe
