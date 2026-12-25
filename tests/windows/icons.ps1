# 起動中の Perchlet のアイコンが、タスクバー、通知領域、スタートでどう見えるかを、暗い画面と明るい画面で撮る。合否は人が見て決める。
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win32 -Name Theme -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr w, string l, uint flags, uint wait, out IntPtr result);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindow(IntPtr kind, string title);
[DllImport("user32.dll")]
public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
[DllImport("user32.dll")]
public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
'@
function Shoot($name) {
  $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $image = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
  $canvas = [System.Drawing.Graphics]::FromImage($image)
  $canvas.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
  $image.Save("$PWD\icons\$name.png")
}
function Start-Key {
  [Win32.Theme]::keybd_event(0x5b, 0, 0, [UIntPtr]::Zero)
  [Win32.Theme]::keybd_event(0x5b, 0, 2, [UIntPtr]::Zero)
  Start-Sleep 3
}
# 通知領域のアイコンは、初めは「∧」の中に隠れている。
Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue |
  Where-Object { $_.GetValue('ExecutablePath') -like '*Perch.exe' } |
  ForEach-Object { Set-ItemProperty $_.PSPath IsPromoted 1 -Type DWord }
# 設定の窓が、タスクバーのボタンを覆わないようにする。
$window = [Win32.Theme]::FindWindow([IntPtr]::Zero, 'Perchlet の設定')
if ($window -eq [IntPtr]::Zero) { throw '設定の窓がない' }
[Win32.Theme]::MoveWindow($window, 100, 0, 560, 600, $true) | Out-Null
New-Item icons -ItemType Directory -Force | Out-Null
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
foreach ($theme in @{ name = 'dark'; light = 0 }, @{ name = 'light'; light = 1 }) {
  foreach ($value in 'SystemUsesLightTheme', 'AppsUseLightTheme') { Set-ItemProperty $key $value $theme.light -Type DWord }
  $done = [IntPtr]::Zero
  [Win32.Theme]::SendMessageTimeout([IntPtr]0xffff, 0x1a, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 3000, [ref]$done) | Out-Null
  Start-Sleep 4
  Shoot $theme.name
  Start-Key
  Shoot "$($theme.name)-start"
  Start-Key
}
