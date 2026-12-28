Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class W { public delegate bool P(IntPtr h, IntPtr l);
[DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
public struct R { public int l,t,r,b; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
public static void All() { EnumWindows((h,l)=>{ if(IsWindowVisible(h)){ var a=new StringBuilder(200); var c=new StringBuilder(200); GetWindowText(h,a,200); GetClassName(h,c,200); R r; GetWindowRect(h,out r); if(r.r-r.l>50) {uint p; GetWindowThreadProcessId(h,out p); string n="?"; try{n=System.Diagnostics.Process.GetProcessById((int)p).ProcessName;}catch{} Console.WriteLine("  ["+c+"] <"+n+"> "+a+" "+r.l+","+r.t+","+r.r+","+r.b);}} return true;}, IntPtr.Zero); }
}
"@
New-Item -ItemType Directory -Force shots | Out-Null
function Shot($name) {
  Get-Process WindowsTerminal,OpenConsole,wsl -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 700
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save("$pwd\shots\$name.png"); Write-Host "== $name $($b.Width)x$($b.Height)"; [W]::All()
}
Get-ComputerInfo -Property OsName, OsVersion | Out-String | Write-Host
Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' -ErrorAction SilentlyContinue | Out-String | Write-Host
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' | Select-Object SmartScreenEnabled | Out-String | Write-Host
# The usual settings of Windows, in case the image turns them off.
Remove-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' EnableSmartScreen -ErrorAction SilentlyContinue
Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' SmartScreenEnabled 'Warn'
$p='HKLM:\SOFTWARE\Policies\Microsoft\Windows'
New-Item "$p\System","$p\OOBE" -Force -ErrorAction SilentlyContinue | Out-Null
Set-ItemProperty "$p\System" EnableSmartScreen 1 -Type DWord
Set-ItemProperty "$p\System" ShellSmartScreenLevel Warn
Set-ItemProperty "$p\OOBE" DisablePrivacyExperience 1 -Type DWord
Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppHost' -ErrorAction SilentlyContinue | Out-String | Write-Host
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' | Select EnableLUA,ConsentPromptBehaviorAdmin | Out-String | Write-Host
[W]::All()
Get-Process | Where-Object { $_.Name -match 'WWAHost|OOBE|CloudExperience|WebExperienceHost|msoobe|FirstLogon' } | ForEach-Object { Write-Host "closing $($_.Name)"; Stop-Process $_ -Force -ErrorAction SilentlyContinue }
Start-Sleep 2
(New-Object -ComObject Shell.Application).MinimizeAll()
Get-Process smartscreen,WindowsTerminal,wsl,SystemPropertiesPerformance -ErrorAction SilentlyContinue | Stop-Process -Force
foreach($k in 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments','HKLM:\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments','HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Associations','HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender','HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy','HKLM:\SOFTWARE\Policies\Microsoft\Edge'){ Write-Host "-- $k"; Get-ItemProperty $k -ErrorAction SilentlyContinue | Out-String | Write-Host }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A=[System.Windows.Automation.AutomationElement]; $all=[System.Windows.Automation.Condition]::TrueCondition
function Tree($match) { $A::RootElement.FindAll('Children',$all) | ForEach-Object { $w=$_; if ("$($w.Current.Name)|$($w.Current.ClassName)|$((Get-Process -Id $w.Current.ProcessId).Name)" -match $match) { Write-Host " window '$($w.Current.Name)' $($w.Current.ClassName) $($w.Current.BoundingRectangle)"; $w.FindAll('Descendants',$all) | Where-Object { $_.Current.Name } | Select-Object -Last 12 | ForEach-Object { Write-Host "   $($_.Current.ControlType.ProgrammaticName) '$($_.Current.Name)' $($_.Current.BoundingRectangle)" } } } }
function Find($name) { foreach($w in $A::RootElement.FindAll('Children',$all)) { foreach($e in $w.FindAll('Descendants',$all)) { if ($e.Current.Name -match $name -and $e.Current.BoundingRectangle.Width -gt 0 -and -not $e.Current.IsOffscreen) { return $e } } } }
function Go($name, $click=$true) { $e=Find $name; if (-not $e) { Write-Host "NOT FOUND $name"; return $false }
  $r=$e.Current.BoundingRectangle; Write-Host "go '$($e.Current.Name)' $r"; [W]::SetCursorPos([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) | Out-Null; Start-Sleep -Milliseconds 500
  if ($click) { [W]::mouse_event(2,0,0,0,[IntPtr]::Zero); Start-Sleep -Milliseconds 80; [W]::mouse_event(4,0,0,0,[IntPtr]::Zero); Start-Sleep 2 }; return $true }
wevtutil sl Microsoft-Windows-SmartScreen/Debug /e:true /q:true 2>&1 | Out-Null
gpupdate /target:computer /force 2>&1 | Out-Null
Stop-Process -Name explorer -Force; Start-Sleep 5; if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer; Start-Sleep 5 }
Start-Sleep 3
[System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Start-Sleep 1; Shot 0-desktop
$file="$env:USERPROFILE\Downloads\jazeera-notch-0.11.0.exe"
New-Item -ItemType Directory -Force "$env:USERPROFILE\Downloads" | Out-Null
Invoke-WebRequest https://jazeera.jellyouness.com/download/windows -OutFile $file -UseBasicParsing
Set-Content $file -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://jazeera.jellyouness.com/`r`nHostUrl=https://raw.githubusercontent.com/JellYouness/notch-island/updates/jazeera-notch-0.11.0.exe"
Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppHost','HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppHost','HKLM:\SOFTWARE\Policies\Microsoft\Windows\System','HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' -ErrorAction SilentlyContinue | Select EnableWebContentEvaluation,PreventOverride,EnableSmartScreen,ShellSmartScreenLevel,SmartScreenEnabled | Format-List | Out-String | Write-Host
function Look($n) { Shot $n; Tree 'SmartScreen|protected|smartscreen'
  if (Find '^More info') { Go '^More info' | Out-Null; Shot "$n-more"; Tree 'SmartScreen|protected|smartscreen'; Go "^Don.t run" | Out-Null }
  Get-Process | Where-Object { $_.Name -match '^smartscreen|jazeera' } | ForEach-Object { Write-Host "   running: $($_.Name)" }
  Get-Process jazeera* -ErrorAction SilentlyContinue | Stop-Process -Force }
# As a normal user, not as an administrator.
$a=New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-WindowStyle Hidden -Command `"whoami /groups | Select-String Label | Out-File C:\level.txt; Invoke-Item '$file'; Start-Sleep 60`""
Register-ScheduledTask -TaskName open -Action $a -Principal (New-ScheduledTaskPrincipal -UserId "$env:COMPUTERNAME\$env:USERNAME" -LogonType Interactive -RunLevel Limited) | Out-Null
Start-ScheduledTask open; Start-Sleep 12; Get-Content C:\level.txt -ErrorAction SilentlyContinue | Write-Host; Look 7-limited
# As a second, ordinary account.
$pw=ConvertTo-SecureString 'Shots-only-2026!' -AsPlainText -Force
New-LocalUser visitor -Password $pw | Out-Null; Add-LocalGroupMember Users visitor -ErrorAction SilentlyContinue
$pub='C:\Users\Public\Downloads\jazeera-notch-0.11.0.exe'; Copy-Item $file $pub; Get-Content $pub -Stream Zone.Identifier | Write-Host
Start-Process powershell -Credential (New-Object pscredential visitor,$pw) -WorkingDirectory C:\ -WindowStyle Hidden -ArgumentList "-Command Invoke-Item '$pub'; Start-Sleep 60"
Start-Sleep 15; Look 8-visitor
Remove-Item $file -Force -ErrorAction SilentlyContinue
Start-Process msedge '--no-first-run --force-renderer-accessibility --window-size=1000,700 https://jazeera.jellyouness.com/#download'
Start-Sleep 10; [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
Start-Sleep 3
foreach($try in 1..3) { if (Find 'commonly downloaded') { break }; Go '^Download for Windows' | Out-Null; foreach($n in 1..8) { Start-Sleep 1; if (Find 'commonly downloaded') { break } } }
Shot 1-download
if (-not (Find 'commonly downloaded')) { Write-Host 'open the list again'; [System.Windows.Forms.SendKeys]::SendWait('^j'); Start-Sleep 2 }
function Point($x,$y) { [W]::SetCursorPos($x-3,$y) | Out-Null; Start-Sleep -Milliseconds 200; [W]::SetCursorPos($x,$y) | Out-Null; Start-Sleep -Milliseconds 600 }
$row=(Find 'commonly downloaded').Current.BoundingRectangle; Point ([int]($row.X+100)) ([int]($row.Y+40)); Go '^More actions' | Out-Null; Shot 3-actions
Go '^Keep$' | Out-Null; Start-Sleep 1; Shot 4-keep
Go '^Open menu$' | Out-Null; Go '^Keep anyway' $false | Out-Null; Start-Sleep 1; Shot 5-showmore
Go '^Keep anyway' | Out-Null; Start-Sleep 2; Shot 6-kept; Tree 'msedge'
Get-ChildItem "$env:USERPROFILE\Downloads" | ForEach-Object { Write-Host $_.Name; Get-Content $_.FullName -Stream Zone.Identifier -ErrorAction SilentlyContinue | Write-Host }
