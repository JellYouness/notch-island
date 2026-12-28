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
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
public static void All() { EnumWindows((h,l)=>{ if(IsWindowVisible(h)){ var a=new StringBuilder(200); var c=new StringBuilder(200); GetWindowText(h,a,200); GetClassName(h,c,200); R r; GetWindowRect(h,out r); if(r.r-r.l>50) Console.WriteLine("  ["+c+"] "+a+" "+r.l+","+r.t+","+r.r+","+r.b);} return true;}, IntPtr.Zero); }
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
Get-Process | Where-Object { $_.Name -match 'smartscreen|jazeera' } | Out-String | Write-Host
