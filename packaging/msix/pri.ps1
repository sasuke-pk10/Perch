# 画像の目録（resources.pri）を作る。これがないと、Windows は大きさや明暗ごとの画像を見つけられない。
param([string]$target)
$ErrorActionPreference = 'Stop'
$name = (Get-Content "$PSScriptRoot/identity.json" -Raw | ConvertFrom-Json).name
$makepri = (Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\makepri.exe' | Sort-Object FullName)[-1].FullName
$work = Join-Path ([IO.Path]::GetTempPath()) 'perchlet-pri'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item "$work/files" -ItemType Directory | Out-Null
Copy-Item "$PSScriptRoot/Assets" "$work/files/Assets" -Recurse

& $makepri createconfig /cf "$work/config.xml" /dq ja-JP /o
if ($LASTEXITCODE) { throw '目録の設定を作れない' }
# 言語や倍率ごとの別パッケージには分けない。
$config = [xml](Get-Content "$work/config.xml" -Raw)
if ($config.resources.packaging) { $config.resources.RemoveChild($config.resources.SelectSingleNode('packaging')) | Out-Null }
$config.Save("$work/config.xml")
& $makepri new /pr "$work/files" /cf "$work/config.xml" /in $name /of $target /o
if ($LASTEXITCODE) { throw '目録を作れない' }

& $makepri dump /if $target /of "$work/dump.xml" /o
if ($LASTEXITCODE) { throw '目録を読めない' }
$images = (Get-ChildItem "$PSScriptRoot/Assets").Name
$dump = Get-Content "$work/dump.xml" -Raw
$missing = $images | Where-Object { -not $dump.Contains($_) }
if ($missing) { throw "目録にない: $missing" }
Write-Host "合格 目録に $($images.Count) 枚の画像がある"
