# 起動中の Perch を次の版に入れ替えると、開き直されることを確かめる。Windows Server では開き直されないので、Windows 11 で動かす。
. "$PSScriptRoot/packaged.ps1"
Add-Type -Namespace Win32 -Name Restart -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
public static extern int GetApplicationRestartSettings(IntPtr process, System.Text.StringBuilder arguments, ref uint size, out uint flags);
'@

# 中身は同じで、版だけが新しい。
python packaging/msix/build.py perch now.msix
if ($LASTEXITCODE) { throw '梱包できない' }
$cargo = Get-Content Cargo.toml -Raw
$version = [version][regex]::Match($cargo, '(?m)^version = "(.+?)"').Groups[1].Value
$next = "$($version.Major).$($version.Minor).$($version.Build + 1)"
Set-Content Cargo.toml $cargo.Replace("version = `"$version`"", "version = `"$next`"") -NoNewline
python packaging/msix/build.py perch next.msix
if ($LASTEXITCODE) { throw '次の版を梱包できない' }
Sign now.msix
Sign next.msix

Add-AppxPackage now.msix
$package = Get-AppxPackage $identity.name
Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!Perch"
Until '起動する' 30 { Get-Process Perch -ErrorAction SilentlyContinue }
$old = Get-Process Perch
# 起動から60秒が過ぎていないと、Windows は開き直さない。
Start-Sleep 65
$old.Refresh()
if ($old.HasExited) { throw '起動した後に終了した' }
$size, $flags = [uint32]1024, [uint32]0
$answer = [Win32.Restart]::GetApplicationRestartSettings($old.Handle, [System.Text.StringBuilder]::new(1024), [ref]$size, [ref]$flags)
if ($answer -or $flags -ne 11) { throw "開き直しを頼んでいない（0x$('{0:x8}' -f $answer)、$flags）" }
Write-Host '合格 開き直しを Windows に頼んでいる'
& "$PSScriptRoot/icons.ps1"

Add-AppxPackage next.msix -ForceApplicationShutdown
$package = Get-AppxPackage $identity.name
if ($package.Version -ne "$next.0") { throw "版が $($package.Version) のまま" }
Until '前の版が閉じる' 10 { $old.HasExited }
Until "起動中に $next へ更新すると、開き直される" 40 { (Get-Process Perch -ErrorAction SilentlyContinue).Path -like "*_$next.0_*" }
