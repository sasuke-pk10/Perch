# 梱包した Perch を導入し、WSL の合図が届くことと、削除で跡が残らないことを確かめる。
. "$PSScriptRoot/packaged.ps1"
$distro = 'Ubuntu-24.04'
Copy-Item Perch.msix signed.msix
Sign signed.msix

reg add 'HKLM\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments' /v Perch.exe /t REG_SZ /d '--remote-debugging-port=9222' /f | Out-Null
Add-AppxPackage signed.msix
$package = Get-AppxPackage $identity.name
Write-Host "合格 導入 $($package.PackageFullName)"
Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!Perch"
Until '起動する' 20 { Get-Process Perch -ErrorAction SilentlyContinue }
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

& "$PSScriptRoot/icons.ps1"
python tests/windows/update.py
if ($LASTEXITCODE) { throw '更新の確認が返らない' }

Get-Process Perch | Stop-Process -Force
Start-Sleep 1
Remove-AppxPackage $package.PackageFullName
Until '削除で専用の場所も消える' 20 { -not (Test-Path $wake) }
