# CI の狭い画面でもアイコンの隣に空きができるよう、検索ボックスをしまう。2つ目のモニターがあれば、そこにもタスクバーを出す。
$ErrorActionPreference = 'Stop'
Set-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced MMTaskbarEnabled 1 -Type DWord
Set-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Search SearchboxTaskbarMode 0 -Type DWord
Stop-Process -Name explorer -Force
Start-Sleep 8
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer; Start-Sleep 6 }
exit 0
