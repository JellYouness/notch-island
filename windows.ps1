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
Start-Sleep 2; Shot 0-desktop
Start-Process msedge '--no-first-run --window-size=1000,700 https://jazeera.jellyouness.com/#download'
Start-Sleep 12; Shot 1-edge
Start-Process msedge 'https://jazeera.jellyouness.com/download/windows'
Start-Sleep 10; Shot 2-download
Get-Process msedge -ErrorAction SilentlyContinue | Stop-Process -Force
$file = "$env:USERPROFILE\Downloads\jazeera-notch-0.10.0.exe"
Get-ChildItem "$env:USERPROFILE\Downloads" | Out-String | Write-Host
Invoke-WebRequest https://jazeera.jellyouness.com/download/windows -OutFile $file -UseBasicParsing
Set-Content $file -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://jazeera.jellyouness.com/`r`nHostUrl=https://raw.githubusercontent.com/JellYouness/notch-island/updates/jazeera-notch-0.10.0.exe"
Start-Process explorer.exe $file
Start-Sleep 10; Shot 3-open
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root=[System.Windows.Automation.AutomationElement]::RootElement
function Names { $root.FindAll('Children',[System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -match 'SmartScreen|protected' -or $_.Current.ClassName -match 'Shell_Dialog|Dim|Block' } | ForEach-Object { $_.FindAll('Descendants',[System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { Write-Host "  ui: $($_.Current.ControlType.ProgrammaticName) '$($_.Current.Name)' $($_.Current.BoundingRectangle)" } } }
Names
[W]::SetCursorPos(5,5) | Out-Null
$more=$root.FindFirst('Descendants',(New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty,'More info')))
if ($more) { $r=$more.Current.BoundingRectangle; [W]::SetCursorPos([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) | Out-Null; [W]::mouse_event(2,0,0,0,[IntPtr]::Zero); [W]::mouse_event(4,0,0,0,[IntPtr]::Zero); Start-Sleep 2; Shot 4-more; Names }
Get-Process | Where-Object { $_.Name -match 'smartscreen|jazeera' } | Out-String | Write-Host
