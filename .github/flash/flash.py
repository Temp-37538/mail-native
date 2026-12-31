"""Quand la place de la page est blanche."""
import base64, glob, re, subprocess
def run(*a): return subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *a], capture_output=True, check=True).stdout
def show(name, path):
    text = base64.b64encode(open(path, "rb").read()).decode()
    for at in range(0, len(text), 3000): print(f"IMG:{name}:{text[at:at + 3000]}")
if glob.glob("echec.png"):
    run("-i", "echec.png", "-vf", "scale=768:-1", "-q:v", "5", "x.jpg"); show("echec", "x.jpg")
W, H = 128, 71
for film in sorted(glob.glob("*.mkv")):
    name = film[:-4]
    times = [float(t) for t in re.findall(r"[\d.]+", subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "frame=pts_time", "-of", "csv=p=0", film], capture_output=True, text=True).stdout)]
    raw = run("-i", film, "-fps_mode", "passthrough", "-vf", f"scale={W}:{H}:flags=area,format=gray", "-f", "rawvideo", "-")
    frames = [raw[at:at + W * H] for at in range(0, len(raw), W * H)]
    values = [(sum(f) // len(f), 100 * sum(p > 180 for p in f) // len(f)) for f in frames]
    print(f"== {name} : {len(frames)} images en {times[-1]:.1f} s")
    last, peak = None, next((i for i, v in enumerate(values) if i > 20 and abs(v[0] - values[20][0]) > 3), 0)
    for i, v in enumerate(values):
        if last is None or abs(v[0] - last[0]) > 1: print(i, f"{times[i] * 1000:.0f} ms gris {v[0]} blanc {v[1]}%")
        last = v
    begin = max(0, peak - 1)
    run("-i", film, "-fps_mode", "passthrough", "-vf", f"select=gte(n\\,{begin}),scale=330:-1,tile=5x3:padding=3:color=blue", "-frames:v", "1", "-q:v", "5", "x.jpg")
    show(name, "x.jpg")
