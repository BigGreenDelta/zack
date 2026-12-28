# Runs at every login of the person on the test machine, without an administrator.
$out = 'C:\probe\out'
$round = @(Get-ChildItem $out -Filter 'inside-*.log').Count + 1
$log = "$out\inside-$round.log"
function say($text) { "$(Get-Date -Format HH:mm:ss) $text" | Out-File $log -Append -Encoding utf8 }
$me = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$admin = ([System.Security.Principal.WindowsPrincipal]$me).IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
say "I am $($me.Name), administrator: $admin, session $((Get-Process -Id $PID).SessionId), home $env:USERPROFILE"
$conhost = '"C:\Windows\System32\conhost.exe" --headless'
if ($round -eq 1) {
    foreach ($length in 0, 300, 800) {
        $line = "$conhost cmd.exe /c echo %time% >> C:\probe\out\beat-key-$length.txt & rem "
        New-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name "Probe $length" -Value $line.PadRight($length, 'x') -Force | Out-Null
    }
    $made = Invoke-CimMethod Win32_Process Create -Arguments @{ CommandLine = "$conhost cmd.exe /c echo %time% >> C:\probe\out\beat-wmi.txt" }
    say "wmi -> $($made.ReturnValue) process $($made.ProcessId)"
}
Start-Sleep 20
foreach ($file in Get-ChildItem $out -Filter 'beat-*.txt') { say "$($file.Name): $(@(Get-Content $file).Count) times" }
say 'done'
logoff
