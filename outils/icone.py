"""L'icone pres de l'horloge : une enveloppe pleine, le rabat en creux.

    python3 outils/icone.py     (il faut rsvg-convert et ImageMagick)

Une image par taille, ses bords sur des pixels entiers : reduite d'une plus
grande, elle serait floue. Blanche pour une barre des taches sombre, noire pour
une claire. Refait les deux fichiers `tray-*.ico` de `crates/mail-app/assets`.
"""
import pathlib
import subprocess
import tempfile

ASSETS = pathlib.Path(__file__).parent.parent / "crates/mail-app/assets"
# De la zone de notification a 100, 125, 150, 175, 200, 250, 300 et 400 %.
SIZES = {16: (14, 10), 20: (18, 14), 24: (22, 16), 28: (26, 18), 32: (28, 20), 40: (36, 26), 48: (44, 32), 64: (58, 42)}
COLORS = {"dark": "#ffffff", "light": "#1a1a1a"}


def envelope(size, color):
    width, height = SIZES[size]
    left, top = (size - width) / 2, (size - height) / 2
    middle, turn, fold = size / 2, size * 0.05, max(size * 0.085, 1.25)
    start, bend, tip = (top + height * part for part in (0.13, 0.56, 0.63))
    flap = f"M{left - 1} {start}L{middle - turn} {bend}Q{middle} {tip} {middle + turn} {bend}L{left + width + 1} {start}"
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}">'
        f'<mask id="flap"><rect width="{size}" height="{size}" fill="#fff"/>'
        f'<path d="{flap}" fill="none" stroke="#000" stroke-width="{fold}" stroke-linejoin="round"/></mask>'
        f'<rect x="{left}" y="{top}" width="{width}" height="{height}" rx="{size * 0.14}" fill="{color}" mask="url(#flap)"/>'
        "</svg>"
    )


with tempfile.TemporaryDirectory() as folder:
    for name, color in COLORS.items():
        pictures = []
        for size in SIZES:
            picture = f"{folder}/{name}-{size}.png"
            subprocess.run(["rsvg-convert", "-o", picture], input=envelope(size, color).encode(), check=True)
            pictures.append(picture)
        subprocess.run(["convert", *pictures, "-type", "TrueColorAlpha", ASSETS / f"tray-{name}.ico"], check=True)
