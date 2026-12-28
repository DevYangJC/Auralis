param([int]$Seconds = 15, [int]$IntervalMs = 25)
Add-Type @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
public static class ForegroundProbe {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder b, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder b, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static string Describe(IntPtr h) {
    var c = new StringBuilder(256); var t = new StringBuilder(512);
    GetClassName(h, c, c.Capacity); GetWindowText(h, t, t.Capacity); uint pid; GetWindowThreadProcessId(h, out pid);
    string name = "?"; try { name = Process.GetProcessById((int)pid).ProcessName; } catch {}
    return "hwnd=" + h.ToInt64() + " pid=" + pid + " process=" + name + " class=" + c + " title=" + t;
  }
}
"@
$end = [DateTime]::UtcNow.AddSeconds($Seconds); $last = [IntPtr]::Zero; $start = [DateTime]::UtcNow; $changes = 0
while ([DateTime]::UtcNow -lt $end) {
  $h = [ForegroundProbe]::GetForegroundWindow()
  if ($h -ne $last) {
    $changes++; $ms = [int]([DateTime]::UtcNow - $start).TotalMilliseconds
    Write-Output ("{0,6}ms {1}" -f $ms, [ForegroundProbe]::Describe($h)); $last = $h
  }
  Start-Sleep -Milliseconds $IntervalMs
}
Write-Output "samples complete; foreground changes=$changes"
