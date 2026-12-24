# 梱包した Perch を導入し、WSL の合図が届くことと、削除で跡が残らないことを確かめる。
$ErrorActionPreference = 'Stop'
$distro = 'Ubuntu-24.04'
$identity = Get-Content packaging/msix/identity.json -Raw | ConvertFrom-Json
function Until($what, $seconds, $check) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) { if (& $check) { Write-Host "合格 $what"; return }; Start-Sleep -Milliseconds 300 }
  throw "不合格 $what"
}
$cert = New-SelfSignedCertificate -Type Custom -Subject $identity.publisher -KeyUsage DigitalSignature `
  -CertStoreLocation Cert:\CurrentUser\My -TextExtension '2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}'
Export-Certificate -Cert $cert -FilePath test.cer | Out-Null
Import-Certificate -FilePath test.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$signtool = (Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\signtool.exe' | Sort-Object FullName)[-1].FullName
Copy-Item Perch.msix signed.msix
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint signed.msix
if ($LASTEXITCODE) { throw '署名できない' }

# 起動中に入れ替える、次の版。中身は同じで、版だけが新しい。
$cargo = Get-Content Cargo.toml -Raw
$version = [version][regex]::Match($cargo, '(?m)^version = "(.+?)"').Groups[1].Value
$next = "$($version.Major).$($version.Minor).$($version.Build + 1)"
Set-Content Cargo.toml $cargo.Replace("version = `"$version`"", "version = `"$next`"") -NoNewline
python packaging/msix/build.py perch next.msix
Set-Content Cargo.toml $cargo -NoNewline
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint next.msix
if ($LASTEXITCODE) { throw '次の版に署名できない' }

reg add 'HKLM\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments' /v Perch.exe /t REG_SZ /d '--remote-debugging-port=9222' /f | Out-Null
Add-AppxPackage signed.msix
$package = Get-AppxPackage $identity.name
Write-Host "合格 導入 $($package.PackageFullName)"
Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!Perch"
Until '起動する' 20 { Get-Process Perch -ErrorAction SilentlyContinue }
$started = Get-Date
$wake = "$env:LOCALAPPDATA\Packages\$($package.PackageFamilyName)\LocalState\wake"
Until '合図の置き場所ができる' 15 { Test-Path $wake }
Start-Sleep 2
# 動いている WSL から置いた合図を、Perch が読んで消すか。
$inside = (wsl.exe -d $distro -- wslpath -u ($wake -replace '\\', '/')).Trim()
wsl.exe -d $distro -- test -d "$inside"
if ($LASTEXITCODE) { throw 'WSL から合図の置き場所が見えない' }
# Perch が先に読んで消すと touch は失敗を返すので、置いて消えるまでを何度か確かめる。
$placed = $false
foreach ($i in 1..5) {
  wsl.exe -d $distro -- touch "$inside/$distro" 2>$null
  if (-not $LASTEXITCODE) { $placed = $true; break }
}
if (-not $placed) { throw 'WSL から合図を置けない' }
Until 'WSL の合図が届く' 10 { -not (Test-Path "$wake\$distro") }

python tests/windows/update.py
if ($LASTEXITCODE) { throw '更新の確認が返らない' }

# 起動から60秒が過ぎていないと、Windows は開き直さない。
$left = 65 - ((Get-Date) - $started).TotalSeconds
if ($left -gt 0) { Start-Sleep $left }
Add-AppxPackage next.msix -ForceApplicationShutdown
$package = Get-AppxPackage $identity.name
if ($package.Version -ne "$next.0") { throw "版が $($package.Version) のまま" }
Until "起動中に $next へ更新すると、開き直される" 40 { (Get-Process Perch -ErrorAction SilentlyContinue).Path -like "*_$next.0_*" }

Get-Process Perch | Stop-Process -Force
Start-Sleep 1
Remove-AppxPackage $package.PackageFullName
Until '削除で専用の場所も消える' 20 { -not (Test-Path $wake) }
