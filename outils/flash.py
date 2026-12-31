"""Ou, et combien de temps, l'image est blanche."""
import base64, glob, re, subprocess
def run(*a): return subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *a], capture_output=True, check=True).stdout
def show(name, path):
    text = base64.b64encode(open(path, "rb").read()).decode()
    for at in range(0, len(text), 3000): print(f"IMG:{name}:{text[at:at + 3000]}")
for png in glob.glob("liste-*.png") + glob.glob("echec.png"):
    run("-i", png, "-vf", "scale=768:-1", "-q:v", "5", "x.jpg"); show(png[:-4], "x.jpg")
W, H = 256, 192
# Barre de gauche, liste, page (sans la place de la notification).
ZONES = {"barre": (12, 30, 50, 130), "liste": (70, 30, 125, 140), "page": (135, 60, 245, 135)}
for film in sorted(glob.glob("*.mkv")):
    name = film[:-4]
    times = [float(t) for t in re.findall(r"[\d.]+", subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "frame=pts_time", "-of", "csv=p=0", film], capture_output=True, text=True).stdout)]
    raw = run("-i", film, "-fps_mode", "passthrough", "-vf", f"scale={W}:{H}:flags=area,format=gray", "-f", "rawvideo", "-")
    frames = [raw[at:at + W * H] for at in range(0, len(raw), W * H)]
    def zone(f, z):
        x0, y0, x1, y1 = ZONES[z]
        px = b"".join(f[y * W + x0:y * W + x1] for y in range(y0, y1))
        return sum(px) // len(px), 100 * sum(p > 200 for p in px) // len(px)
    values = [{z: zone(f, z) for z in ZONES} for f in frames]
    first = values[0]
    start = next((i for i, v in enumerate(values) if sum(abs(v[z][0] - first[z][0]) > 4 for z in ZONES) >= 2), 0)
    print(f"== {name} : {len(frames)} images, change a {start}")
    last = None
    for i, v in enumerate(values):
        if v != last: print(i, f"{(times[i] - times[start]) * 1000:.0f} ms", " ".join(f"{z} {m}/{w}%" for z, (m, w) in v.items()))
        last = v
    begin = max(0, start - 2)
    run("-i", film, "-fps_mode", "passthrough", "-vf", f"select=gte(n\\,{begin}),scale=400:-1,tile=5x6:padding=3:color=blue", "-frames:v", "1", "-q:v", "5", "x.jpg")
    show(name, "x.jpg")
