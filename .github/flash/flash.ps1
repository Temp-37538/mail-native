param($case)
. ./outils/fenetre.ps1
Add-Type -Namespace Win -Name Etc -MemberDefinition @'
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte code, int what, IntPtr extra);
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(int what, int size, int[] value, int save);
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(int what, int size, IntPtr value, int save);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
'@
# Les animations, coupees sur ces machines.
[Win.Etc]::SystemParametersInfo(0x49, 8, [int[]](8, 1), 3)
[Win.Etc]::SystemParametersInfo(0x1043, 0, [IntPtr]1, 3)
[Win.Etc]::SystemParametersInfo(0x2017, 0, [IntPtr]20, 3)
function Open-List { foreach ($key in @(0x5B, 0), @(0x4E, 0), @(0x4E, 2), @(0x5B, 2)) { [Win.Etc]::keybd_event($key[0], 0, $key[1], [IntPtr]::Zero) } }
function Test-Banner {
  $picture = New-Object System.Drawing.Bitmap 1, 1
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(960, 690, 0, 0, $picture.Size)
  $color = $picture.GetPixel(0, 0)
  [Math]::Min([Math]::Min($color.R, $color.G), $color.B) -gt 200
}
function Click-Screen($x, $y) {
  [Win.Mouse]::SetCursorPos($x, $y) | Out-Null
  Start-Sleep -Milliseconds 400
  [Win.Mouse]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 80
  [Win.Mouse]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
}
$page = "<html><body style='background:#ffffff'><table width='100%' bgcolor='#ffffff'><tr><td style='color:#222;padding:40px'><h1>Les plans du salon</h1><p>Bonjour, voici les plans.</p></td></tr></table></body></html>"
function Send-Html($subject) {
  $id = [guid]::NewGuid()
  "From: Lea <lea@atelier.example>`r`nTo: moi@boite.example`r`nSubject: $subject`r`nMessage-ID: <$id@atelier.example>`r`nDate: $([DateTime]::UtcNow.ToString('r').Replace('GMT', '+0000'))`r`nMIME-Version: 1.0`r`nContent-Type: text/html; charset=utf-8`r`n`r`n$page`r`n" | Set-Content -NoNewline mail.eml
  curl.exe -sSk --url smtps://localhost:4022 --user "moi@boite.example:abcdefghijklmnop" --mail-from moi@boite.example --mail-rcpt moi@boite.example -T mail.eml
}
function Film($name, $subject, $html, $seconds = 7, $list = $null) {
  if ($html) { Send-Html $subject } else { Send-Mail $subject }
  foreach ($i in 1..100) { if (Test-Banner) { break }; Start-Sleep -Milliseconds 200 }
  Test-That "$name : affichee" (Test-Banner)
  if ($list) { Start-Sleep 8; Open-List; Start-Sleep 3; Save-Screen "liste-$name" }
  $film = Start-Process ffmpeg -PassThru -RedirectStandardError "$name.txt" -ArgumentList "-hide_banner -y -f gdigrab -framerate 60 -draw_mouse 0 -offset_x 560 -offset_y 200 -video_size 440x360 -i desktop -t $seconds -c:v libx264 -preset ultrafast -qp 0 $name.mkv"
  Start-Sleep -Milliseconds 1500
  if ($list) { Click-Screen $list[0] $list[1] } else { Click-Screen 830 660 }
  $film.WaitForExit()
  Save-Screen "fin-$name"
}
function Hide-App($app) { $app.CloseMainWindow() | Out-Null; Start-Sleep 2 }
$env:MAIL_MESURE = "$pwd/mesure.log"
$app = Connect-Gmail
Open-List; Start-Sleep 3; Press " " 1; Press "{ESC}" 1
Show-App $app
Click-At $app 72 692 1
Click-At $app 130 188 1
Click-At $app 942 500 1
Press "{ESC}" 1
if ($case -like "premier*") {
  foreach ($i in 1..5) {
    $app.Kill(); $app.WaitForExit(); Start-Sleep 2
    Remove-Item mesure.log -ErrorAction SilentlyContinue
    $app = Start-Process "out/Mail-essai.exe" "--arriere-plan" -PassThru
    Start-Sleep 14
    Film "premier-$i" "Salon $i" $true 15
    "mesure $i"; Get-Content mesure.log
  }
} else {
  Hide-App $app; Film "suivant-0" "Salon 0" $true 15
  foreach ($i in 1..6) { Hide-App $app; Film "suivant-$i" "Salon $i" ($i -ne 3) 6 }
}
Get-Content mesure.log
$app.Kill()
