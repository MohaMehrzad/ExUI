"""Regenerate the native resources from the checked-out ExUI web design."""
import re
import shutil
import struct
import subprocess
from pathlib import Path
from fontTools.ttLib import TTFont

root = Path(__file__).resolve().parents[1]
web = root.parent / "web"
out = root / "Resources"
out.mkdir(exist_ok=True)
modules = web / "node_modules"
font = TTFont(modules / "@fontsource-variable/plus-jakarta-sans/files/plus-jakarta-sans-latin-wght-normal.woff2",
              recalcTimestamp=False)
font.flavor = None
font.save(out / "PlusJakartaSans.ttf")
shutil.copyfile(web / "public/licenses/plus-jakarta-sans.txt", out / "PlusJakartaSans-LICENSE.txt")
shutil.copyfile(modules / "geist/dist/fonts/geist-mono/GeistMono-Regular.ttf", out / "GeistMono-Regular.ttf")
shutil.copyfile(modules / "geist/LICENSE.txt", out / "GeistMono-LICENSE.txt")

# Keep the exact artwork, including its original gradients, emboss and shadow.
source = (web / "components/project-mark.tsx").read_text()
paths = dict(re.findall(r'const (\w+) = "(M[^"]+)";', source))
svg = source[source.index("<svg "):source.index("</svg>") + 6]
svg = svg[:svg.index(" className")] + ' xmlns="http://www.w3.org/2000/svg">' + svg[svg.index(">")+1:]
svg = re.sub(r'\{id \+ "-(\w+)"\}', r'"\1"', svg)
svg = re.sub(r'\{ref\("(\w+)"\)\}', r'"url(#\1)"', svg)
svg = re.sub(r'd=\{(\w+)\}', lambda m: 'd="' + paths[m[1]] + '"', svg)
svg = re.sub(r'(stop|stroke|flood)(Color|Width|Opacity|Linecap|Linejoin)', lambda m: m[1] + "-" + m[2].lower(), svg)
if "{" in svg:
    raise ValueError("Inspect the updated project mark before converting it.")
subprocess.run(["rsvg-convert", "--width", "504", "--output", out / "ProjectMark.png"],
               input=svg.encode(), check=True)

# Match scripts/bundle-mac.sh and retain the original PNG for the sidebar.
icon = (web / "public/icon-512.png").read_bytes()
if struct.unpack(">II", icon[16:24]) != (512, 512):
    raise ValueError("Expected the ExUI 512 pt icon.")
def chunk(kind, data):
    return kind + struct.pack(">I", len(data) + 8) + data
(out / "ExUI.icns").write_bytes(chunk(b"icns", chunk(b"ic09", icon) + chunk(b"ic14", icon)))
(out / "ExUI.png").write_bytes(icon)
