# 起動中の Perchlet が、タスクバーと通知領域でどう見えるかを、暗い画面と明るい画面で撮る。合否は人が見て決める。
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win32 -Name Theme -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr w, string l, uint flags, uint wait, out IntPtr result);
'@
# 通知領域のアイコンは、初めは「∧」の中に隠れている。
Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue |
  Where-Object { $_.GetValue('ExecutablePath') -like '*Perch.exe' } |
  ForEach-Object { Set-ItemProperty $_.PSPath IsPromoted 1 -Type DWord }
New-Item icons -ItemType Directory -Force | Out-Null
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
foreach ($theme in @{ name = 'dark'; light = 0 }, @{ name = 'light'; light = 1 }) {
  foreach ($value in 'SystemUsesLightTheme', 'AppsUseLightTheme') { Set-ItemProperty $key $value $theme.light -Type DWord }
  $done = [IntPtr]::Zero
  [Win32.Theme]::SendMessageTimeout([IntPtr]0xffff, 0x1a, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 3000, [ref]$done) | Out-Null
  Start-Sleep 4
  $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $image = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
  $canvas = [System.Drawing.Graphics]::FromImage($image)
  $canvas.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
  $image.Save("$PWD\icons\$($theme.name).png")
}
