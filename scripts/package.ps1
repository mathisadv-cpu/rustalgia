# Compile Rustalgia et fabrique l'installateur dans dist/.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot; Push-Location $root
try {
  $v = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
  cargo build --release --locked --target-dir target/rel; if ($LASTEXITCODE) { throw 'cargo' }
  $iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
  if (!$iscc) { throw 'Inno Setup 6 introuvable' }
  & $iscc /Qp "/DVersion=$v" "/DBuildDir=$root\target\rel\release" installer\rustalgia.iss; if ($LASTEXITCODE) { throw 'iscc' }
  Get-Item "dist\rustalgia-$v-setup.exe"
} finally { Pop-Location }
