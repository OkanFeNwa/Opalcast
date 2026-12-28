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
# Con la chiave di firma prepara anche i file che servono agli aggiornamenti automatici.
$key = "$env:USERPROFILE\.tauri\opalcast.key"
if (Test-Path $key) {
  $version = (Get-Content src-tauri\Cargo.toml | Select-String '^version = "(.+)"').Matches[0].Groups[1].Value
  $package = "$PSScriptRoot\dist\Opalcast-aggiornamento.exe"
  Copy-Item $env:OPALCAST_PACCHETTO $package
  npx.cmd --yes $cli signer sign --private-key-path $key --password '""' --app-version $version $package | Out-Null
  if ($LASTEXITCODE) { throw 'Firma non riuscita' }
  $latest = @{ version = $version; platforms = @{ 'windows-x86_64' = @{
    signature = [IO.File]::ReadAllText("$package.sig")
    url = "https://github.com/OkanFeNwa/Opalcast/releases/download/v$version/Opalcast-aggiornamento.exe" } } }
  # Senza BOM, che renderebbe il JSON illeggibile per l'app.
  [IO.File]::WriteAllText("$PSScriptRoot\dist\latest.json", ($latest | ConvertTo-Json -Depth 4))
}
Get-ChildItem dist
