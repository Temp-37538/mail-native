# Mesure le lancement de l'appli sous Windows : voir lancement.yml.
param([string]$Folder, [int]$Times = 6)
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Runtime.InteropServices; using System.Threading;
public static class Start {
  [DllImport("ntdll.dll")] static extern int NtSetSystemInformation(int what, ref int value, int size);
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr p, int a, out IntPtr t);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool LookupPrivilegeValue(string s, string n, out long id);
  [StructLayout(LayoutKind.Sequential, Pack=4)] struct Priv { public int Count; public long Id; public int On; }
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool AdjustTokenPrivileges(IntPtr t, bool all, ref Priv n, int l, IntPtr a, IntPtr b);
  // Oublie les fichiers gardes en memoire, comme apres un redemarrage.
  public static int Forget() {
    IntPtr t; OpenProcessToken(Process.GetCurrentProcess().Handle, 0x28, out t);
    var n = new Priv { Count = 1, On = 2 }; LookupPrivilegeValue(null, "SeProfileSingleProcessPrivilege", out n.Id);
    AdjustTokenPrivileges(t, false, ref n, 0, IntPtr.Zero, IntPtr.Zero);
    int bad = 0;
    foreach (int what in new[] { 2, 3, 4 }) { int v = what; bad |= NtSetSystemInformation(80, ref v, 4); }
    return bad;
  }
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

$exes = Get-ChildItem $Folder -Filter *.exe | Sort-Object Name
$exes | ForEach-Object { "{0,10}  {1}" -f $_.Length, $_.Name }
foreach ($mode in "tiede", "froid", "neuf") {
  $all = [ordered]@{}
  foreach ($i in 0..$Times) {
    foreach ($exe in $exes) {
      $run = $exe.FullName
      if ($mode -eq "neuf") {
        # Un fichier que l'antivirus n'a jamais vu.
        $run = "$env:RUNNER_TEMP/neuf-$(Get-Random).exe"
        Copy-Item $exe.FullName $run
        $stream = [IO.File]::Open($run, 'Append'); $stream.Write([Guid]::NewGuid().ToByteArray(), 0, 16); $stream.Close()
      }
      if ($mode -eq "froid") { $bad = [Start]::Forget(); if ($bad) { "Oubli refuse : $bad" } }
      $lines = [Start]::Run($run, 2500)
      if ($mode -eq "neuf") { Remove-Item $run -ErrorAction SilentlyContinue }
      # Le premier tour prepare.
      if ($i -eq 0) { continue }
      foreach ($line in $lines) {
        $ms, $name = $line -split "`t", 2
        $name = ($name -replace '^.*ms: ', '') -replace ' \(.*', ''
        if ($name -notin "CreateProcess", "run", "app built", "window visible", "first frame presented") { continue }
        $key = "{0,-24} {1,-12}" -f $name, $exe.BaseName
        if (-not $all.Contains($key)) { $all[$key] = [Collections.Generic.List[int]]::new() }
        $all[$key].Add([int]$ms)
      }
    }
  }
  "=== $mode"
  foreach ($key in $all.Keys | Sort-Object) { $s = @($all[$key] | Sort-Object); "{0} {1,6}  ({2})" -f $key, $s[[int][Math]::Floor($s.Count / 2)], ($all[$key] -join ' ') }
}
