"""Generates the clove brand SVGs from one geometry. Run: python3 brand/make.py"""
import math, os
os.chdir(os.path.dirname(os.path.abspath(__file__)))

# The c: a thick arc with round ends, open to the right.
CX, CY, R, STROKE, GAP = 50, 50, 31, 19, 42  # GAP: half-opening in degrees
a = math.radians(GAP)
x0, y0 = CX + R * math.cos(a), CY - R * math.sin(a)
x1, y1 = CX + R * math.cos(a), CY + R * math.sin(a)
C_PATH = f"M{x0:.2f} {y0:.2f} A{R} {R} 0 1 0 {x1:.2f} {y1:.2f}"

# The clove: teardrop, tip up, sitting in the counter.
CLOVE = "M50 8 C62 28 74 52 70 76 C68 90 32 90 30 76 C26 52 38 28 50 8Z"
CLOVE_TF = "translate(53 51) rotate(16) scale(0.33) translate(-50 -49)"

def mark(c, clove):
    return (f'<path d="{C_PATH}" fill="none" stroke="{c}" stroke-width="{STROKE}" stroke-linecap="round"/>'
            f'<path d="{CLOVE}" transform="{CLOVE_TF}" fill="{clove}"/>')

# Bottle: garlic-shoot green, with the peeled clove in pale yellow.
INK, PAPER, BOTTLE, BOTTLE_LIGHT = "#16201b", "#f1f2ec", "#2f6b4c", "#7cc49b"
BOTTLE_HI, BOTTLE_LO, CREAM, PEEL = "#2f6b4c", "#163a28", "#f3efd6", "#e3c95e"
def svg(body, vb="0 0 100 100"):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}">{body}</svg>\n'

open("mark.svg", "w").write(svg(f"<title>clove</title>{mark(INK, BOTTLE)}"))
open("mark-on-dark.svg", "w").write(svg(f"<title>clove</title>{mark(PAPER, BOTTLE_LIGHT)}"))
open("favicon.svg", "w").write(svg(f'<title>clove</title><rect width="100" height="100" rx="22" fill="{BOTTLE}"/><g transform="translate(9 9) scale(.82)">{mark(CREAM, PEEL)}</g>'))
# Menu-bar template image: alpha only.
open("tray.svg", "w").write(svg(mark("#000", "#000")))
print(C_PATH)
