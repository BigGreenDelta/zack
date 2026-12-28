# Installs Zack from its installer, opens it from the Start menu, takes pictures and uninstalls it.
#   scripts/desktop/capture-windows.ps1 <Zack-windows-x64-setup.exe> <out>
param([string]$Setup, [string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$report = Join-Path $Out 'report.txt'
Set-Content $report "$((Get-CimInstance Win32_OperatingSystem).Caption)"
$script:bad = 0
function Note($text) { Write-Host $text; Add-Content $report $text }
function Check($what, $yes) { if ($yes) { Note "ok    $what" } else { Note "FAIL  $what"; $script:bad = 1 } }

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool paint);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint how, uint x, uint y, uint data, UIntPtr extra);
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(200); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(uint a, uint b, string path, uint how);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
}
'@
function Shot($name, $window) {
  $r = New-Object Win+Rect
  if ($window) { [void][Win]::GetWindowRect($window, [ref]$r) }
  else { $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $r.R = $b.Width; $r.B = $b.Height }
  $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path (Resolve-Path $Out) "$name.png"))
}
function Window {
  foreach ($i in 1..40) {
    $p = Get-Process zack-app -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
    if ($p) { return $p.MainWindowHandle }
    Start-Sleep -Milliseconds 250
  }
}
function Entry {
  Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue |
    Get-ItemProperty | Where-Object DisplayName -like 'Zack*' | Select-Object -First 1
}

$p = Start-Process $Setup -ArgumentList '--quiet', '--no-launch' -PassThru
Check 'the installer ends well' ($p.WaitForExit(60000) -and $p.ExitCode -eq 0)
$entry = Entry
Check 'Zack is in Apps & features' ($null -ne $entry)
Note ($entry | Format-List DisplayName, DisplayVersion, Publisher, DisplayIcon, InstallLocation, UninstallString | Out-String).Trim()
$link = Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter 'Zack*.lnk' | Select-Object -First 1
Check 'Zack is in the Start menu' ($null -ne $link)
$target = (New-Object -ComObject WScript.Shell).CreateShortcut($link.FullName).TargetPath
Check "the Start menu entry leads to a program ($target)" (Test-Path $target)
Check 'zack:// belongs to Zack' ((Get-ItemProperty 'HKCU:\Software\Classes\zack\shell\open\command' -ErrorAction SilentlyContinue).'(default)' -like '*zack-app*')
[Drawing.Icon]::ExtractAssociatedIcon($target).ToBitmap().Save((Join-Path (Resolve-Path $Out) 'icon.png'))

$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$data = "$env:APPDATA\zack-app"
New-Item -ItemType Directory -Force $data | Out-Null
foreach ($theme in 'dark', 'light', 'black', 'glass') {
  Set-Content "$data\theme" "$theme steel"
  Start-Process $target -ArgumentList '--mock'
  $h = Window
  Check "the $theme window opens" ($null -ne $h)
  if (-not $h) { continue }
  [void][Win]::MoveWindow($h, 20, 20, [Math]::Min(1440, $screen.Width - 40), [Math]::Min(900, $screen.Height - 80), $true)
  [void][Win]::SetForegroundWindow($h)
  Start-Sleep 2
  Shot $theme $h
  if ($theme -eq 'dark') {
    [void][Win]::MoveWindow($h, 20, 20, 960, 600, $true); Start-Sleep 1; Shot 'dark-small' $h
    [void][Win]::ShowWindow($h, 3); Start-Sleep 1; Shot 'desktop-maximized'
  }
  # WM_CLOSE, what the close button sends.
  [void][Win]::SendMessage($h, 0x10, 0, 0)
  Start-Sleep 1.5
  Check "closing the $theme window ends Zack" ($null -eq (Get-Process zack-app -ErrorAction SilentlyContinue))
  Get-Process zack-app -ErrorAction SilentlyContinue | Stop-Process -Force
}

# Glass over a loud wallpaper. A server without a graphics card has no Acrylic: then the window is solid
# and the theme popover says why.
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' EnableTransparency 1
python (Join-Path $PSScriptRoot 'loud.py') "$env:TEMP\loud.png"
[void][Win]::SystemParametersInfo(20, 0, "$env:TEMP\loud.png", 3)
Note "graphics: $((Get-CimInstance Win32_VideoController).Name -join ', '), build $([Environment]::OSVersion.Version.Build)"
foreach ($look in 'glass 0', 'glass 50', 'glass 100', 'light 0', 'light 50', 'light 100') {
  $theme, $n = $look -split ' '
  Set-Content "$data\theme" "$theme steel ${theme}:$n"
  Start-Process $target -ArgumentList '--mock'
  $h = Window
  Check "the $theme window opens at glass $n" ($null -ne $h)
  if (-not $h) { continue }
  [void][Win]::MoveWindow($h, 60, 40, [Math]::Min(1300, $screen.Width - 120), [Math]::Min(820, $screen.Height - 120), $true)
  $r = New-Object Win+Rect; [void][Win]::GetWindowRect($h, [ref]$r)
  # Windows lets no script take the front. A click on the empty sidebar does.
  [Win]::Click($r.L + 100, $r.B - 150); Start-Sleep 2
  Shot "glass-$theme-$n-active"
  if ($n -eq '100') {
    [Win]::Click($r.L + 70, $r.B - 80); Start-Sleep 1; Shot "glass-$theme-$n-popover"
    $other = Start-Process notepad -PassThru; Start-Sleep 2; Shot "glass-$theme-$n-inactive"
    Stop-Process $other -Force
  }
  Get-Process zack-app -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
}

Remove-Item "$data\theme"
Start-Process $target; [void](Window)
Start-Process $target; Start-Sleep 3
Check 'a second start stays one app' (@(Get-Process zack-app -ErrorAction SilentlyContinue).Count -eq 1)
Get-Process zack-app -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 1

cmd /c "$($entry.UninstallString) --quiet"
foreach ($i in 1..40) { if (-not (Test-Path $target)) { break }; Start-Sleep -Milliseconds 500 }
Check 'uninstalling removes the program' (-not (Test-Path $target))
Check 'and the Start menu entry' (-not (Test-Path $link.FullName))
Check 'and the entry in Apps & features' ($null -eq (Entry))
Check "and keeps a person's own files" (Test-Path $data)
exit $script:bad
