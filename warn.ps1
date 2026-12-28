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
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A=[System.Windows.Automation.AutomationElement]; $all=[System.Windows.Automation.Condition]::TrueCondition
function Tree($match) { $A::RootElement.FindAll('Children',$all) | ForEach-Object { $w=$_; if ("$($w.Current.Name)|$($w.Current.ClassName)|$((Get-Process -Id $w.Current.ProcessId).Name)" -match $match) { Write-Host " window '$($w.Current.Name)' $($w.Current.ClassName) $($w.Current.BoundingRectangle)"; $w.FindAll('Descendants',$all) | Where-Object { $_.Current.Name } | Select-Object -Last 12 | ForEach-Object { Write-Host "   $($_.Current.ControlType.ProgrammaticName) '$($_.Current.Name)' $($_.Current.BoundingRectangle)" } } } }
function Find($name) { foreach($w in $A::RootElement.FindAll('Children',$all)) { foreach($e in $w.FindAll('Descendants',$all)) { if ($e.Current.Name -match $name -and $e.Current.BoundingRectangle.Width -gt 0 -and -not $e.Current.IsOffscreen) { return $e } } } }
function Go($name, $click=$true) { $e=Find $name; if (-not $e) { Write-Host "NOT FOUND $name"; return $false }
  $r=$e.Current.BoundingRectangle; Write-Host "go '$($e.Current.Name)' $r"; [W]::SetCursorPos([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) | Out-Null; Start-Sleep -Milliseconds 500
  if ($click) { [W]::mouse_event(2,0,0,0,[IntPtr]::Zero); Start-Sleep -Milliseconds 80; [W]::mouse_event(4,0,0,0,[IntPtr]::Zero); Start-Sleep 2 }; return $true }

Get-ComputerInfo -Property OsName, OsVersion | Out-String | Write-Host
$ErrorActionPreference='Continue'
bcdedit | Select-String testsigning | Out-String | Write-Host
Select-String -Path C:\Windows\System32\drivers\etc\hosts -Pattern 'smartscreen|microsoft' | Out-String | Write-Host
Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' SmartScreenEnabled 'Warn'
$p='HKLM:\SOFTWARE\Policies\Microsoft\Windows\System'; if (-not (Test-Path $p)) { New-Item $p -Force | Out-Null }
Set-ItemProperty $p EnableSmartScreen 1 -Type DWord; Set-ItemProperty $p ShellSmartScreenLevel Warn
Get-Process WWAHost,smartscreen -ErrorAction SilentlyContinue | Stop-Process -Force
(New-Object -ComObject Shell.Application).MinimizeAll()
$zone="[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://jazeera.jellyouness.com/`r`nHostUrl=https://raw.githubusercontent.com/JellYouness/notch-island/updates/jazeera-notch-0.11.0.exe"
$dir='C:\Users\Public\Downloads'
Add-Type -OutputAssembly "$dir\brand-new-test.exe" -OutputType WindowsApplication -TypeDefinition "class T { static void Main() { System.Threading.Thread.Sleep(20000); } static string x=`"$([guid]::NewGuid())`"; }"
Invoke-WebRequest https://jazeera.jellyouness.com/download/windows -OutFile "$dir\jazeera-notch-0.11.0.exe" -UseBasicParsing
foreach($n in 'brand-new-test','jazeera-notch-0.11.0') {
  Set-Content "$dir\$n.exe" -Stream Zone.Identifier $zone
  Start-Process explorer.exe "$dir\$n.exe"; Start-Sleep 12
  Shot $n; Tree 'SmartScreen|protected|smartscreen'
  if (Find '^More info') { Go '^More info' | Out-Null; Shot "$n-more"; Tree 'SmartScreen|protected|smartscreen'; Go "^Don.t run" | Out-Null }
  Get-Process | Where-Object { $_.Name -match '^smartscreen|jazeera|brand' } | ForEach-Object { Write-Host "   running: $($_.Name)" }
  Get-Process jazeera*,brand* -ErrorAction SilentlyContinue | Stop-Process -Force
}
