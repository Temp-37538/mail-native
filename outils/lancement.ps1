# Mesure le lancement de l'appli sous Windows : voir lancement.yml.
param([string]$Exe, [string]$What, [int]$Times = 8, [switch]$Fresh)
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Runtime.InteropServices; using System.Threading;
public static class Start {
  delegate bool Each(IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, int[] r);
  public static List<string> Run(string exe, int wait) {
    var found = new List<string>();
    var info = new ProcessStartInfo(exe) { UseShellExecute = false, RedirectStandardError = true };
    info.Environment["ZGX_PROFILE"] = "1";
    var clock = Stopwatch.StartNew();
    var app = Process.Start(info);
    found.Add(clock.ElapsedMilliseconds + "\tCreateProcess");
    app.ErrorDataReceived += (s, e) => { if (e.Data != null && (e.Data.Contains("mark") || e.Data.StartsWith("PH"))) lock (found) found.Add(clock.ElapsedMilliseconds + "\t" + e.Data); };
    app.BeginErrorReadLine();
    bool shown = false;
    while (clock.ElapsedMilliseconds < wait) {
      if (!shown) EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); var r = new int[4];
        if (p == app.Id && IsWindowVisible(w) && GetWindowRect(w, r) && r[2] - r[0] > 500) { shown = true; lock (found) found.Add(clock.ElapsedMilliseconds + "\twindow visible"); return false; } return true; }, IntPtr.Zero);
      Thread.Sleep(2);
    }
    found.Add((long)app.TotalProcessorTime.TotalMilliseconds + "\tCPU ms");
    app.Kill(true); app.WaitForExit(); Thread.Sleep(500);
    return found;
  }
}
'@
$all = [ordered]@{}
foreach ($i in 1..$Times) {
  $run = $Exe
  if ($Fresh) {
    # Un fichier que l'antivirus n'a jamais vu.
    $run = "$env:RUNNER_TEMP/neuf-$i-$(Get-Random).exe"
    Copy-Item $Exe $run
    $stream = [IO.File]::Open($run, 'Append'); $stream.Write([Guid]::NewGuid().ToByteArray(), 0, 16); $stream.Close()
  }
  $lines = [Start]::Run($run, 5000)
  if ($i -eq 1) { "--- $What, premier lancement, detail"; $lines }
  foreach ($line in $lines) {
    $ms, $name = $line -split "`t", 2
    $name = ($name -replace '^.*ms: ', '') -replace '[\d.]+', 'N'
    if (-not $all.Contains($name)) { $all[$name] = [Collections.Generic.List[int]]::new() }
    if ($all[$name].Count -lt $i) { $all[$name].Add([int]$ms) }
  }
  if ($Fresh) { Remove-Item $run -ErrorAction SilentlyContinue }
}
"=== $What : mediane (tous)"
foreach ($name in $all.Keys) { $s = $all[$name] | Sort-Object; "{0,6}  {1}  ({2})" -f @($s)[[int][Math]::Floor(@($s).Count / 2)], $name, ($all[$name] -join ' ') }
