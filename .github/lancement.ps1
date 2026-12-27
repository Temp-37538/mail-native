# Mesure le lancement de l'appli sous Windows : voir lancement.yml.
param([string]$Folder)
Add-Type -AssemblyName System.Drawing
$parts = @(Get-ChildItem "$PSHOME/ref/*.dll" | ForEach-Object FullName) + @([System.Drawing.Bitmap].Assembly.Location) + @(Get-ChildItem "$PSHOME/System.Private.Windows.*.dll" | ForEach-Object FullName)
Add-Type -ReferencedAssemblies $parts -TypeDefinition @'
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
  // Combien de temps avant que la fenetre cachee de `hidden` revienne.
  public static long Back(string exe, int hidden) {
    var clock = Stopwatch.StartNew(); Process.Start(new ProcessStartInfo(exe) { UseShellExecute = false }); bool shown = false;
    while (!shown && clock.ElapsedMilliseconds < 8000) {
      EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); var r = new int[4];
        if (p == hidden && IsWindowVisible(w) && GetWindowRect(w, r) && r[2] - r[0] > 500) { shown = true; return false; } return true; }, IntPtr.Zero);
      Thread.Sleep(1);
    }
    return clock.ElapsedMilliseconds;
  }
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr w, int[] p);
  // Les instants ou la liste des mails change a l'ecran, jusqu'a son dernier etat.
  public static string List(string exe, int wait) {
    var clock = Stopwatch.StartNew(); var app = Process.Start(new ProcessStartInfo(exe) { UseShellExecute = false });
    IntPtr window = IntPtr.Zero; long visible = 0; var seen = new List<KeyValuePair<long, int>>();
    while (clock.ElapsedMilliseconds < wait) {
      if (window == IntPtr.Zero) { EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); var r = new int[4];
        if (p == app.Id && IsWindowVisible(w) && GetWindowRect(w, r) && r[2] - r[0] > 500) { window = w; visible = clock.ElapsedMilliseconds; return false; } return true; }, IntPtr.Zero); Thread.Sleep(1); continue; }
      var at = new int[] { 280, 130 }; ClientToScreen(window, at); long now = clock.ElapsedMilliseconds;
      using (var b = new System.Drawing.Bitmap(300, 450)) {
        using (var g = System.Drawing.Graphics.FromImage(b)) g.CopyFromScreen(at[0], at[1], 0, 0, b.Size);
        var d = b.LockBits(new System.Drawing.Rectangle(0, 0, 300, 450), System.Drawing.Imaging.ImageLockMode.ReadOnly, System.Drawing.Imaging.PixelFormat.Format32bppRgb);
        var all = new int[300 * 450]; Marshal.Copy(d.Scan0, all, 0, all.Length); b.UnlockBits(d);
        int light = 0; foreach (int c in all) if ((c & 0xFF) > 110) light++;
        if (seen.Count == 0 || seen[seen.Count - 1].Value != light) seen.Add(new KeyValuePair<long, int>(now, light));
      }
    }
    app.Kill(true); app.WaitForExit(); Thread.Sleep(700);
    int last = seen.Count == 0 ? 0 : seen[seen.Count - 1].Value; long full = -1;
    foreach (var one in seen) if (last > 500 && one.Value > last * 0.7) { full = one.Key; break; }
    var told = new List<string>(); foreach (var one in seen) if (told.Count < 8) told.Add(one.Key + ":" + one.Value);
    return visible + "\t" + full + "\t" + string.Join(" ", told);
  }
}
'@



if (-not $Folder) { "Script pret"; return }
foreach ($mode in "tiede", "froid") {
  $all = @{}
  foreach ($i in 0..$(if ($mode -eq "tiede") { 6 } else { 4 })) {
    foreach ($exe in Get-ChildItem $Folder -Filter *.exe | Sort-Object Name) {
      if ($mode -eq "froid") { $bad = [Start]::Forget(); if ($bad) { "Oubli refuse : $bad" } }
      $one = [Start]::List($exe.FullName, $(if ($mode -eq "tiede") { 4000 } else { 12000 }))
      "$mode $i $($exe.BaseName) $one"
      if ($i -eq 0) { continue }
      $visible, $full, $rest = $one -split "`t"
      foreach ($pair in @("fenetre", $visible), @("liste", $full)) { $key = "$($pair[0]) $($exe.BaseName)"; if (-not $all[$key]) { $all[$key] = @() }; $all[$key] += [int]$pair[1] }
    }
  }
  foreach ($key in $all.Keys | Sort-Object) { $s = @($all[$key] | Sort-Object); "=== $mode, $key : $($s[[Math]::Floor($s.Count / 2)]) ms ($($all[$key] -join ' '))" }
}
