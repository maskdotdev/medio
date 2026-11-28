"""Draws Medio's app icon, an M made of waveform bars on a graphite squircle, into
assets/Medio.icns.

    python3 -I scripts/make-icon.py                  # the chosen style -> assets/Medio.icns
    python3 -I scripts/make-icon.py --sheet out.png  # every style side by side, with small sizes

Needs Pillow and macOS iconutil.
"""

import pathlib
import shutil
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter

ROOT = pathlib.Path(__file__).resolve().parent.parent
SS = 4  # supersampling
SIZE = 1024 * SS
TILE = 824 * SS  # Apple's macOS icon grid: an 824 pt tile centred in 1024
INSET = (SIZE - TILE) // 2

RED_TOP, RED_BOTTOM = (255, 104, 92), (226, 46, 38)  # the app's record red, lit from above
WHITE = (246, 246, 248)
STYLE = "scope"


def squircle_mask(size: int, n: float = 5.0) -> Image.Image:
    """A superellipse |x|^n + |y|^n <= 1, close to Apple's continuous-corner tile."""
    mask = Image.new("L", (size, size), 0)
    px = mask.load()
    half = size / 2
    for y in range(size):
        ny = abs((y + 0.5 - half) / half) ** n
        if ny >= 1:
            continue
        nx = (1 - ny) ** (1 / n)
        for x in range(int(round(half - nx * half)), int(round(half + nx * half))):
            px[x, y] = 255
    return mask


def vertical(size, top, bottom) -> Image.Image:
    w, h = size
    img = Image.new("RGB", (w, h))
    d = ImageDraw.Draw(img)
    for y in range(h):
        t = y / max(1, h - 1)
        d.line([(0, y), (w, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    return img


# How loud each diagonal bar is, from the stem inwards: the diagonals carry a little sound
# rather than stepping down evenly, so the M reads as a waveform and not a barcode.
AMPLITUDE = [1.18, 0.78, 1.08, 0.70, 0.94]


def m_bars(wave: bool = True) -> list[tuple[float, float, float, float]]:
    """The M as waveform bars: two full-height bars for each stem, and between them bars that
    step down to the middle like the M's diagonals meeting at its vertex."""
    n, stem = 13, 2
    pitch, bar = 40 * SS, 26 * SS
    height = 440 * SS
    width = (n - 1) * pitch + bar
    left, top = (TILE - width) / 2, (TILE - height) / 2
    middle = (n - 1) // 2
    drop, stroke = 0.52 * height, 0.34 * height
    bars = []
    for i in range(n):
        x = left + i * pitch
        edge = min(i, n - 1 - i)  # bars from the nearer outside edge
        if edge < stem:
            y0, y1 = top, top + height
        else:
            t = (edge - stem + 1) / (middle - stem + 1)
            length = stroke * (AMPLITUDE[edge - stem] if wave else 1.0)
            centre = top + drop * t + stroke / 2
            y0, y1 = centre - length / 2, centre + length / 2
        bars.append((x, y0, x + bar, y1))
    return bars


def bars_mask(bars) -> Image.Image:
    mask = Image.new("L", (TILE, TILE), 0)
    d = ImageDraw.Draw(mask)
    for x0, y0, x1, y1 in bars:
        d.rounded_rectangle([x0, y0, x1, y1], radius=(x1 - x0) / 2, fill=255)
    return mask


def draw(style: str) -> Image.Image:
    canvas = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    # Soft shadow under the tile, as the system's own icons carry.
    tile_mask = squircle_mask(TILE)
    shadow = Image.new("L", (SIZE, SIZE), 0)
    shadow.paste(tile_mask.point(lambda v: v * 0.45), (INSET, INSET + 10 * SS))
    shadow = shadow.filter(ImageFilter.GaussianBlur(14 * SS))
    canvas.paste((0, 0, 0, 255), (0, 0), shadow)

    tile = vertical((TILE, TILE), (46, 48, 56), (18, 19, 23)).convert("RGBA")
    wave = not style.endswith("-even")
    style = style.removesuffix("-even")
    bars = m_bars(wave)
    if style == "red":
        tile.paste(vertical((TILE, TILE), RED_TOP, RED_BOTTOM), (0, 0), bars_mask(bars))
    elif style == "white":
        # White strokes, with the vertex (where the record button sits on the app) in red.
        middle = len(bars) // 2
        tile.paste(WHITE, (0, 0), bars_mask([b for i, b in enumerate(bars) if i != middle]))
        tile.paste(vertical((TILE, TILE), RED_TOP, RED_BOTTOM), (0, 0), bars_mask([bars[middle]]))
    elif style == "scope":
        # As the live scope draws a take: older sound on the left fades into the dark.
        fill = Image.new("RGB", (TILE, TILE))
        d = ImageDraw.Draw(fill)
        x_min, x_max = bars[0][0], bars[-1][2]
        for x in range(TILE):
            t = min(1.0, max(0.0, (x - x_min) / (x_max - x_min)))
            a = 0.38 + 0.62 * t
            d.line([(x, 0), (x, TILE)], fill=tuple(round(18 + (c - 18) * a) for c in RED_TOP))
        tile.paste(fill, (0, 0), bars_mask(bars))
    else:
        sys.exit(f"unknown style {style}")

    canvas.paste(tile, (INSET, INSET), tile_mask)
    return canvas.resize((1024, 1024), Image.LANCZOS)


def sheet(path: pathlib.Path) -> None:
    """Each style at 320 px, then at the Dock's 128 and Finder's list 32 at their real size."""
    styles = ["red-even", "red", "white", "scope"]
    cell = 360
    out = Image.new("RGB", (cell * len(styles), 540), (236, 236, 240))
    d = ImageDraw.Draw(out)
    for i, style in enumerate(styles):
        icon = draw(style)
        x = i * cell
        out.paste(icon.resize((320, 320), Image.LANCZOS), (x + 20, 10), icon.resize((320, 320), Image.LANCZOS))
        out.paste(icon.resize((128, 128), Image.LANCZOS), (x + 40, 350), icon.resize((128, 128), Image.LANCZOS))
        out.paste(icon.resize((32, 32), Image.LANCZOS), (x + 200, 398), icon.resize((32, 32), Image.LANCZOS))
        out.paste(icon.resize((16, 16), Image.LANCZOS), (x + 250, 406), icon.resize((16, 16), Image.LANCZOS))
        d.text((x + 40, 500), style, fill=(40, 40, 44))
    out.save(path)
    print(path)


def main() -> None:
    if len(sys.argv) == 3 and sys.argv[1] == "--sheet":
        sheet(pathlib.Path(sys.argv[2]))
        return
    if not shutil.which("iconutil"):
        sys.exit("iconutil not found (macOS only)")
    icon = draw(STYLE)
    out = ROOT / "assets"
    out.mkdir(exist_ok=True)
    icon.save(out / "Medio-1024.png")
    with tempfile.TemporaryDirectory() as tmp:
        iconset = pathlib.Path(tmp) / "Medio.iconset"
        iconset.mkdir()
        for pt in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                px = pt * scale
                name = f"icon_{pt}x{pt}{'@2x' if scale == 2 else ''}.png"
                icon.resize((px, px), Image.LANCZOS).save(iconset / name)
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(out / "Medio.icns")], check=True)
    print(out / "Medio.icns")


if __name__ == "__main__":
    main()
