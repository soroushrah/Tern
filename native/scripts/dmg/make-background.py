#!/usr/bin/env python3
"""Draws the .dmg window's background (Finder shows Tern and Applications on it): background.png and @2x.
   python3 native/scripts/dmg/make-background.py   (needs Pillow; the PNGs are kept in the repo)"""
import os
from PIL import Image, ImageDraw, ImageFont, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
W, H = 660, 440            # the window's content (points)
APP, APPS = (170, 196), (490, 196)   # icon centres (dmgbuild places the icons there)
CLAY = (224, 138, 99); INK = (28, 31, 38); MUTED = (96, 104, 118); FAINT = (150, 156, 168)

def font(size, bold=False):
    for p in (["/System/Library/Fonts/SFNSRounded.ttf"] if bold else []) + ["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Helvetica.ttc"]:
        try:
            f = ImageFont.truetype(p, size)
            if bold:
                try: f.set_variation_by_name("Bold")
                except Exception: pass
            return f
        except Exception: continue
    return ImageFont.load_default()

def draw(scale):
    s = lambda v: int(round(v * scale))
    img = Image.new("RGB", (s(W), s(H)), (250, 248, 246))
    # a soft warm glow behind the two icons
    glow = Image.new("RGBA", img.size, (250, 248, 246, 0)); g = ImageDraw.Draw(glow)  # transparent in the page colour (no grey rim when blurred)
    for (x, y), c in ((APP, (224, 138, 99, 70)), (APPS, (122, 162, 255, 45))):
        g.ellipse([s(x - 120), s(y - 110), s(x + 120), s(y + 110)], fill=c)
    glow = glow.filter(ImageFilter.GaussianBlur(s(46)))
    img.paste(glow, (0, 0), glow)
    d = ImageDraw.Draw(img)
    # title
    t = "Install Tern"; f = font(s(26), True)
    d.text((s(W / 2), s(42)), t, font=f, fill=INK, anchor="mm")
    d.text((s(W / 2), s(72)), "Drag Tern into the Applications folder", font=font(s(14)), fill=MUTED, anchor="mm")
    # the arrow from Tern to Applications (dashed, with a head)
    y = s(APP[1] - 8); x0, x1 = s(APP[0] + 78), s(APPS[0] - 82)
    dash, gap, w = s(10), s(7), s(4)
    x = x0
    while x < x1 - s(16):
        d.line([(x, y), (min(x + dash, x1 - s(16)), y)], fill=CLAY, width=w); x += dash + gap
    d.polygon([(x1, y), (x1 - s(16), y - s(10)), (x1 - s(16), y + s(10))], fill=CLAY)
    # the first-launch help card
    cx0, cy0, cx1, cy1 = s(40), s(300), s(W - 40), s(412)
    d.rounded_rectangle([cx0, cy0, cx1, cy1], radius=s(14), fill=(255, 255, 255), outline=(232, 228, 224), width=max(1, s(1)))
    d.text((cx0 + s(20), cy0 + s(16)), "First time opening Tern?", font=font(s(14), True), fill=INK)
    d.text((cx0 + s(20), cy0 + s(40)), "If macOS says Tern can't be opened (it is not from the App Store):", font=font(s(12.5)), fill=MUTED)
    steps = ["System Settings", "Privacy & Security", "Open Anyway"]
    x = cx0 + s(20); yy = cy0 + s(68); f2 = font(s(12.5), True)
    for i, st in enumerate(steps):
        tw = d.textlength(st, font=f2)
        d.rounded_rectangle([x, yy, x + tw + s(20), yy + s(26)], radius=s(8), fill=(253, 241, 235), outline=(240, 205, 188), width=max(1, s(1)))
        d.text((x + s(10), yy + s(13)), st, font=f2, fill=(160, 82, 48), anchor="lm")
        x += tw + s(20)
        if i < len(steps) - 1:
            d.text((x + s(9), yy + s(13)), "›", font=font(s(16), True), fill=FAINT, anchor="mm"); x += s(18)
    d.text((x + s(14), yy + s(13)), "then open Tern again", font=font(s(12.5)), fill=MUTED, anchor="lm")
    return img

draw(1).save(os.path.join(HERE, "background.png"))
draw(2).save(os.path.join(HERE, "background@2x.png"))
print("written", HERE)
