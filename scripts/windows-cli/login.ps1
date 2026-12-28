# A real login of a person without rights on this machine, through its own remote desktop.
# login.ps1 <script that runs in that login> <how many logins>
param([string]$Inside, [int]$Rounds)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force C:\probe\out | Out-Null
Copy-Item $Inside C:\probe\inside.ps1
function Shot($name) {
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($bmp).CopyFromScreen(0, 0, 0, 0, $bmp.Size)
    $bmp.Save("C:\probe\out\$name.png")
}
$name = 'Jörg Test'
$secret = ConvertTo-SecureString ([guid]::NewGuid().ToString() + 'Aa1!') -AsPlainText -Force
New-LocalUser -Name $name -Password $secret | Out-Null
Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $name
Add-LocalGroupMember -SID 'S-1-5-32-555' -Member $name
icacls C:\probe /grant "${name}:(OI)(CI)F" /T /Q | Out-Null
$server = 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server'
Set-ItemProperty $server fDenyTSConnections 0
Set-ItemProperty "$server\WinStations\RDP-Tcp" fPromptForPassword 0
Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' 'Probe' 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\probe\inside.ps1'
New-Item -Force 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' DisablePrivacyExperience 1
New-Item -Force 'HKCU:\Software\Microsoft\Terminal Server Client' | Out-Null
Set-ItemProperty 'HKCU:\Software\Microsoft\Terminal Server Client' AuthenticationLevelOverride 0
Start-Service TermService
# The password in the form that only this user on this machine can read.
@"
full address:s:127.0.0.2
username:s:$env:COMPUTERNAME\$name
password 51:b:$(ConvertFrom-SecureString $secret)
prompt for credentials:i:0
authentication level:i:0
screen mode id:i:1
desktopwidth:i:1024
desktopheight:i:700
"@ | Set-Content -Encoding unicode C:\probe\person.rdp
foreach ($round in 1..$Rounds) {
    $window = Start-Process mstsc.exe -ArgumentList 'C:\probe\person.rdp' -PassThru
    $log = "C:\probe\out\inside-$round.log"
    $until = (Get-Date).AddSeconds(100)
    $shots = 0
    while (-not ((Test-Path $log) -and (Select-String -Quiet 'done' $log))) {
        if ((Get-Date) -gt $until) { "login $round did not finish"; query user; break }
        Start-Sleep 5
        # An unsigned file asks once whether to connect. Enter alone would be No.
        $shots += 1
        if ($shots -in 1, 3, 6, 12) { Shot "login-$round-$shots" }
        if ($shots -eq 1 -and -not (Test-Path $log)) {
            [void](New-Object -ComObject WScript.Shell).AppActivate($window.Id)
            [Windows.Forms.SendKeys]::SendWait('%y')
            Start-Sleep 1
            [Windows.Forms.SendKeys]::SendWait('%n')
        }
    }
    Start-Sleep 5
    if (-not $window.HasExited) { $window.Kill() }
    Start-Sleep 5
}
foreach ($file in Get-ChildItem C:\probe\out -Include *.log, *.txt -Recurse) { "######## $($file.Name)"; Get-Content $file }
