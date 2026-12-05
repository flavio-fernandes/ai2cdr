#!/usr/bin/env python3
"""Generate the app icon and the .dmg window background (needs Pillow).

usage: make_art.py [OUT_DIR]   (default: packaging)

Writes:
  icon-1024.png                     app icon source (the build turns it into .icns)
  dmg-background.png, @2x.png       600x400 Finder window background with the arrow
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageFont

FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"

# dmg window layout, in points (must match packaging/dmg_settings.py)
W, H = 600, 400
APP_X, APPS_X, ICON_Y = 150, 450, 190
ICON_SIZE = 128


def font(path, size):
    return ImageFont.truetype(path, size)


def icon(size=1024):
    s = size
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    # macOS icon grid: ~80% body with soft shadow
    pad = int(s * 0.10)
    r = int(s * 0.18)
    shadow = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((pad, pad + s * 0.02, s - pad, s - pad + s * 0.02), r, fill=(0, 0, 0, 110))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(s * 0.02)))

    body = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    grad = Image.new("RGBA", (s, s))
    gd = ImageDraw.Draw(grad)
    top, bottom = (38, 44, 66), (16, 19, 31)
    for y in range(s):
        t = y / (s - 1)
        gd.line([(0, y), (s, y)], fill=tuple(int(a + (b - a) * t) for a, b in zip(top, bottom)) + (255,))
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle((pad, pad, s - pad, s - pad), r, fill=255)
    body.paste(grad, (0, 0), mask)
    img.alpha_composite(body)

    d = ImageDraw.Draw(img)
    # "AI" and "CDR" labels
    d.text((s * 0.5, s * 0.33), "AI", font=font(FONT_BOLD, int(s * 0.17)), fill=(236, 239, 247), anchor="mm")
    d.text((s * 0.5, s * 0.71), "CDR", font=font(FONT_BOLD, int(s * 0.17)), fill=(236, 239, 247), anchor="mm")
    # laser beam: glowing red line with a down arrow between the labels
    beam = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    bd = ImageDraw.Draw(beam)
    x0, x1, y = s * 0.24, s * 0.76, s * 0.52
    bd.line([(x0, y), (x1, y)], fill=(255, 40, 40, 255), width=int(s * 0.022))
    glow = beam.filter(ImageFilter.GaussianBlur(s * 0.025))
    img.alpha_composite(glow)
    img.alpha_composite(glow)
    img.alpha_composite(beam)
    d = ImageDraw.Draw(img)
    d.line([(x0 + s * 0.02, y), (x1 - s * 0.02, y)], fill=(255, 225, 225, 255), width=int(s * 0.007))
    return img


def background(scale):
    w, h = W * scale, H * scale
    img = Image.new("RGB", (w, h))
    d = ImageDraw.Draw(img)
    top, bottom = (250, 250, 252), (232, 235, 242)
    for y in range(h):
        t = y / (h - 1)
        d.line([(0, y), (w, y)], fill=tuple(int(a + (b - a) * t) for a, b in zip(top, bottom)))

    d.text((w / 2, 46 * scale), "AI to CDR", font=font(FONT_BOLD, 26 * scale), fill=(30, 34, 48), anchor="mm")
    d.text((w / 2, 76 * scale), "Illustrator to CorelDRAW for the laser cutter",
           font=font(FONT, 13 * scale), fill=(100, 106, 122), anchor="mm")

    # arrow from the app icon to the Applications folder
    half = ICON_SIZE / 2 + 22
    ax0, ax1, ay = (APP_X + half) * scale, (APPS_X - half) * scale, ICON_Y * scale
    color = (226, 52, 52)
    d.line([(ax0, ay), (ax1 - 16 * scale, ay)], fill=color, width=6 * scale)
    d.polygon([(ax1, ay), (ax1 - 24 * scale, ay - 15 * scale), (ax1 - 24 * scale, ay + 15 * scale)], fill=color)

    d.text((w / 2, 320 * scale), "Drag AI to CDR onto the Applications folder",
           font=font(FONT_BOLD, 15 * scale), fill=(30, 34, 48), anchor="mm")
    d.text((w / 2, 344 * scale), "First launch: System Settings > Privacy & Security > Open Anyway",
           font=font(FONT, 11 * scale), fill=(110, 116, 132), anchor="mm")
    return img


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "packaging"
    os.makedirs(out, exist_ok=True)
    icon().save(os.path.join(out, "icon-1024.png"))
    background(1).save(os.path.join(out, "dmg-background.png"))
    background(2).save(os.path.join(out, "dmg-background@2x.png"))
    print("wrote", out)


if __name__ == "__main__":
    main()
