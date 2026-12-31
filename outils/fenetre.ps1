# Les gestes des essais de l'appli sous Windows, sur GitHub : voir interface.yml.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
# Juste apres minuit, les mails d'il y a une heure passent sous « Hier » : une
# ligne de plus dans la liste, et les clics tombent a cote. La, c'est encore le soir.
if ([DateTime]::UtcNow.Hour -lt 8) { tzutil /s "Pacific Standard Time" }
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
# Le faux Gmail, depuis l'ecran de connexion.
function Connect-Gmail {
  $app = Open-App
  Save-Screen 1-connexion
  Press "{TAB}{ENTER}" 2
  Save-Screen 2-gmail
  Press "moi@boite.example" 1
  Press "{TAB}" 1
  Press "abcd efgh ijkl mnop" 1
  Press "{ENTER}" 25
  Save-Screen 3-reception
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
# Quand l'image change, en millisecondes, pendant qu'on tourne la molette. La
# souris est a 150 points au-dessus : sa ligne, qui s'eclaire, ne compte pas.
function Measure-Wheel($what, $x, $y, $notches) {
  $point = [int[]]($x, $y)
  [Win.Mouse]::ClientToScreen($script:window, $point) | Out-Null
  [Win.Mouse]::SetCursorPos($point[0], $point[1] - 150) | Out-Null
  # Une premiere fois a vide : le temps de se preparer ne compte pas.
  foreach ($count in 0, $notches) {
    Start-Sleep -Milliseconds 700
    $pictures = [Collections.Generic.List[object]]::new()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $turned = 0
    while ($clock.ElapsedMilliseconds -lt 700 + 50 * $count) {
      if ($turned -lt $count -and $clock.ElapsedMilliseconds -ge 50 * $turned) {
        [Win.Mouse]::mouse_event(0x800, 0, 0, -120, [IntPtr]::Zero)
        $turned++
      }
      $picture = [System.Drawing.Bitmap]::new(60, 80)
      [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($point[0], $point[1], 0, 0, $picture.Size)
      $pictures.Add(@($clock.ElapsedMilliseconds, $picture))
    }
  }
  $last = ""
  $changes = foreach ($one in $pictures) {
    $stream = [IO.MemoryStream]::new()
    $one[1].Save($stream, [System.Drawing.Imaging.ImageFormat]::Bmp)
    $now = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream.ToArray()))
    if ($now -ne $last) { $one[0] }
    $last = $now
  }
  "Molette, $what, $notches crans, $($pictures.Count) captures, change a : $($changes -join ' ')"
}
# Un mail qui arrive dans le faux Gmail.
function Send-Mail($subject, $text = "Bonjour, voici les plans du salon.") {
  $id = [guid]::NewGuid()
  $subject = "=?utf-8?B?$([Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($subject)))?="
  "From: Lea <lea@atelier.example>`r`nTo: moi@boite.example`r`nSubject: $subject`r`nMessage-ID: <$id@atelier.example>`r`nDate: $([DateTime]::UtcNow.ToString('r').Replace('GMT', '+0000'))`r`n`r`n$text`r`n" |
    Set-Content -NoNewline mail.eml
  curl.exe -sSk --url smtps://localhost:4022 --user "moi@boite.example:abcdefghijklmnop" --mail-from moi@boite.example --mail-rcpt moi@boite.example -T mail.eml
  Test-That "Parti" ($LASTEXITCODE -eq 0)
}
