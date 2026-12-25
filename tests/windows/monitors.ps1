# 仮想ディスプレイを入れて、2つ目のモニターとして広げる。CI の使い捨ての Windows だけで使う。
param([Parameter(Mandatory)] [string] $Driver)
$ErrorActionPreference = 'Stop'

$inf = (Resolve-Path "$Driver\IddSampleDriver\IddSampleDriver.inf").Path
$catalog = (Get-ChildItem $Driver -Recurse -Filter *.cat | Select-Object -First 1).FullName
$signer = (Get-AuthenticodeSignature $catalog).SignerCertificate
$file = Join-Path $env:TEMP 'monitor.cer'
[IO.File]::WriteAllBytes($file, $signer.Export('Cert'))
foreach ($store in 'Root', 'TrustedPublisher') {
    Import-Certificate $file -CertStoreLocation "Cert:\LocalMachine\$store" | Out-Null
}
pnputil /add-driver $inf /install
Start-Process (Get-ChildItem $Driver -Recurse -Filter IddSampleApp.exe | Select-Object -First 1).FullName
Start-Sleep 8
DisplaySwitch.exe /extend
Start-Sleep 5

& "$PSScriptRoot\taskbar.ps1"
