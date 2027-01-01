# Makes docs/preview.gif again, after the island's look changed: python tools/preview.py path/to/gifski.exe
# Needs Pillow and gifski (https://gif.ski). It fetches the album's cover from Apple's iTunes.
import json, math, pathlib, subprocess, sys, urllib.request
from PIL import Image, ImageDraw

root = pathlib.Path(__file__).resolve().parent.parent
cover = root / "target/preview-cover.jpg"
if not cover.exists():
    found = json.load(urllib.request.urlopen("https://itunes.apple.com/search?term=faye+webster+kingston&entity=song&limit=1"))
    urllib.request.urlretrieve(found["results"][0]["artworkUrl100"].replace("100x100", "600x600"), cover)
subprocess.run(["cargo", "test", "-p", "island", "--", "--ignored", "the_readme_has_a_moving_picture"], cwd=root, check=True)
frames = sorted((root / "target/preview").glob("[0-9][0-9][0-9][0-9].png"))
done = root / "target/preview/done"
done.mkdir(exist_ok=True)
W, H = Image.open(frames[0]).size

# A wallpaper of flat hills: few colours, so the GIF keeps them for the island.
big = Image.new("RGB", (W * 2, H * 2), (188, 214, 217))
draw = ImageDraw.Draw(big)
draw.ellipse((W * 1.45, H * 0.62, W * 1.45 + 190, H * 0.62 + 190), fill=(244, 236, 214))
for base, swing, wave, shift, colour in [
    (0.62, 0.060, 5.0, 0.4, (150, 187, 192)),
    (0.73, 0.055, 7.0, 2.1, (108, 152, 160)),
    (0.85, 0.045, 6.0, 4.0, (66, 110, 121)),
]:
    top = [(x, H * 2 * (base + swing * math.sin(x / W / 2 * wave + shift))) for x in range(0, W * 2 + 8, 8)]
    draw.polygon(top + [(W * 2, H * 2), (0, H * 2)], fill=colour)
wall = big.resize((W, H), Image.LANCZOS)

# Windows' arrow, drawn large and made smaller for smooth edges.
arrow = Image.new("RGBA", (30 * 8, 44 * 8))
shape = [(2, 2), (2, 33), (9.5, 26), (14.5, 38), (19.5, 36), (14.5, 24.5), (25, 24.5)]
pen = ImageDraw.Draw(arrow)
pen.polygon([(x * 8, y * 8) for x, y in shape], fill="white")
pen.line([(x * 8, y * 8) for x, y in shape + shape[:2]], fill="black", width=14, joint="curve")
arrow = arrow.resize((30, 44), Image.LANCZOS)

# Where the pointer is, by second. The cards open and close as it comes and goes.
OUT, ON, BUTTON, TAB, TEXT, AWAY = (0.80, 0.80), (0.56, 0.09), (0.80, 0.09), (0.84, 0.24), (0.62, 0.45), (0.30, 0.45)
path = [
    (0, OUT), (0.4, OUT), (1.0, ON), (3.1, ON), (3.7, OUT), (4.8, OUT), (5.4, ON), (10.3, ON), (10.9, OUT),
    (17.9, OUT), (18.5, BUTTON), (19.4, BUTTON), (20.3, TAB), (21, TAB), (21.6, TEXT), (22.1, TEXT), (22.7, AWAY),
    (23.6, AWAY), (24.4, OUT), (99, OUT),
]


def pointer(t):
    for (t0, a), (t1, b) in zip(path, path[1:]):
        if t < t1:
            k = (t - t0) / (t1 - t0)
            k = k * k * (3 - 2 * k)
            return tuple(round((p + (q - p) * k) * size) for p, q, size in zip(a, b, (W, H)))


for i, file in enumerate(frames):
    frame = wall.copy()
    island = Image.open(file).convert("RGBA")
    frame.paste(island, (0, 0), island)
    for part in sorted(file.parent.glob(file.stem + "-*.png")):
        shown = int(part.stem.split("-")[2]) / 100
        part = Image.open(part).convert("RGBA")
        frame.paste(part, (0, 0), part.getchannel("A").point(lambda a: round(a * shown)))
    frame.paste(arrow, pointer(i * 0.03), arrow)
    frame.save(done / file.name, compress_level=1)

out = root / "docs/preview.gif"
size = ["-W", str(W), "-H", str(H)]
subprocess.run([sys.argv[1], "-r", "33", "-Q", "90", *size, "-q", "-o", str(out), *[f.name for f in frames]], cwd=done, check=True)
print(f"{out}: {len(frames)} frames, {W} x {H}, {out.stat().st_size / 1e6:.1f} MB")
