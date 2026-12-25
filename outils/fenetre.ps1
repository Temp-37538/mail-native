# Les gestes des essais de l'appli sous Windows, sur GitHub : voir interface.yml.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
function Save-Screen($name) {
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
  $picture.Save("$pwd/$name.png")
}
function Press($keys, $seconds) {
  [System.Windows.Forms.SendKeys]::SendWait($keys)
  Start-Sleep -Seconds $seconds
}
Add-Type -Namespace Win -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, int[] point);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(int what, int x, int y, int data, IntPtr extra);
'@
# Reste d'abord sur le bouton, comme une personne : l'info-bulle s'ouvre.
function Click-At($app, $x, $y, $seconds, $right) {
  $point = [int[]]($x, $y)
  [Win.Mouse]::ClientToScreen($script:window, $point) | Out-Null
  [Win.Mouse]::SetCursorPos($point[0] - 3, $point[1]) | Out-Null
  Start-Sleep -Milliseconds 100
  [Win.Mouse]::SetCursorPos($point[0], $point[1]) | Out-Null
  Start-Sleep -Milliseconds 1200
  [Win.Mouse]::mouse_event($(if ($right) { 8 } else { 2 }), 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 80
  [Win.Mouse]::mouse_event($(if ($right) { 16 } else { 4 }), 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Seconds $seconds
}
# La couleur d'un point de la fenetre.
function Get-Color($x, $y) {
  $point = [int[]]($x, $y)
  [Win.Mouse]::ClientToScreen($script:window, $point) | Out-Null
  $picture = New-Object System.Drawing.Bitmap 1, 1
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($point[0], $point[1], 0, 0, $picture.Size)
  $picture.GetPixel(0, 0)
}
function Test-Alive($app) {
  $app.Refresh()
  $reason = "$env:LOCALAPPDATA/mail-native/erreur.txt"
  if (Test-Path $reason) { Get-Content $reason }
  if ($app.HasExited) { Write-Error "Ferme avec le code $($app.ExitCode)"; exit 1 }
}
function Show-App($app) {
  (New-Object -ComObject WScript.Shell).AppActivate($app.Id) | Out-Null
  Start-Sleep -Seconds 1
}
function Open-App {
  $app = Start-Process "out/Mail-$env:VERSION.exe" -PassThru
  Start-Sleep -Seconds 12
  Test-Alive $app
  # Gardee : cachee, Windows en donnerait une autre, interne.
  $script:window = $app.MainWindowHandle
  Show-App $app
  $app
}
function Close-App($app) {
  Test-Alive $app
  $app.CloseMainWindow() | Out-Null
  if (-not $app.WaitForExit(5000)) { Write-Error "Ne se ferme pas"; exit 1 }
}
function Test-That($what, $ok) {
  "$what : $ok"
  if (-not $ok) { Save-Screen echec; Write-Error $what; exit 1 }
}
# Combien d'images differentes un cran de molette donne : une seule, il saute.
function Measure-Wheel($x, $y) {
  $point = [int[]]($x, $y)
  [Win.Mouse]::ClientToScreen($script:window, $point) | Out-Null
  [Win.Mouse]::SetCursorPos($point[0], $point[1]) | Out-Null
  # Une premiere fois a vide : le temps de se preparer ne compte pas.
  foreach ($notch in 0, -120) {
    Start-Sleep -Milliseconds 500
    $pictures = [Collections.Generic.List[System.Drawing.Bitmap]]::new()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    [Win.Mouse]::mouse_event(0x800, 0, 0, $notch, [IntPtr]::Zero)
    while ($clock.ElapsedMilliseconds -lt 700) {
      $picture = [System.Drawing.Bitmap]::new(60, 160)
      [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($point[0], $point[1], 0, 0, $picture.Size)
      $pictures.Add($picture)
    }
  }
  $seen = $pictures | ForEach-Object {
    $stream = [IO.MemoryStream]::new()
    $_.Save($stream, [System.Drawing.Imaging.ImageFormat]::Bmp)
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream.ToArray()))
  } | Select-Object -Unique
  Write-Host "Molette : $($pictures.Count) captures, $(@($seen).Count) images"
  @($seen).Count
}
