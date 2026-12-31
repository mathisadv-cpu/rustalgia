# Récupère les bibliothèques natives (libmpv, ONNX Runtime, DirectML) dans vendor/.
$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
$sha = '721c1c46019044bf605bfd1bbdc5bef75fdb05c25e79100c3fa8f104bbef2796'
$root = Split-Path $PSScriptRoot
$zip = Join-Path ([IO.Path]::GetTempPath()) 'rustalgia-native-1.zip'
Invoke-WebRequest 'https://github.com/mathisadv-cpu/rustalgia/releases/download/native-1/rustalgia-native-1.zip' -OutFile $zip
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha) { throw 'Empreinte incorrecte' }
Expand-Archive $zip (Join-Path $root 'vendor') -Force
