"""Puts several screenshots on one sheet: sheet.py OUT IN..."""
import sys, gi
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf as G
import os
out, names = sys.argv[1], [n for n in sys.argv[2:] if os.path.exists(n) or print("missing", n)]
rows = (len(names) + 1) // 2
sheet = G.Pixbuf.new(G.Colorspace.RGB, False, 8, 2000, rows * 667)
for i, n in enumerate(names):
    x, y = i % 2 * 1000, i // 2 * 667
    p = G.Pixbuf.new_from_file(n)
    p.composite(sheet, x, y, 1000, 666, x, y, 1000 / p.get_width(), 666 / p.get_height(),
                G.InterpType.BILINEAR, 255)
sheet.savev(out, "png", [], [])
