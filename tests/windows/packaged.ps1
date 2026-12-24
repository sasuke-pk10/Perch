# 梱包した Perch を確かめる時の、共通の道具。
$ErrorActionPreference = 'Stop'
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
function Sign($package) {
  & $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $package
  if ($LASTEXITCODE) { throw "$package に署名できない" }
}
