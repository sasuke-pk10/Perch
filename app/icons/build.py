#!/usr/bin/env python3
"""アイコンの画像を、svg から作り直す。Mac の Google Chrome で描く。

使い方: python3 app/icons/build.py

perch.svg を縮めるだけだと小さいサイズで目が潰れるので、16・24・32 ピクセルの辺りは専用の絵を使う。
"""

import base64
import json
import struct
import subprocess
import tempfile
from pathlib import Path

ICONS = Path(__file__).resolve().parent
ASSETS = ICONS.parent.parent / "packaging/msix/Assets"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
TARGETS = (16, 20, 24, 32, 40, 48, 64, 256)


def source(size):
    drawn = 16 if size < 20 else 24 if size < 32 else 32 if size < 48 else None
    return ICONS / (f"perch-{drawn}.svg" if drawn else "perch.svg")


def draw(sizes):
    """サイズごとの PNG。背景は透過のまま。"""
    jobs = [[size, "data:image/svg+xml;base64," + base64.b64encode(source(size).read_bytes()).decode()] for size in sizes]
    page = """<body><script>
(async () => {
  const done = {};
  for (const [size, url] of JOBS) {
    const image = new Image(size, size);
    image.src = url;
    await image.decode();
    const canvas = Object.assign(document.createElement('canvas'), { width: size, height: size });
    canvas.getContext('2d').drawImage(image, 0, 0, size, size);
    done[size] = canvas.toDataURL('image/png').split(',')[1];
  }
  document.body.textContent = JSON.stringify(done);
})();
</script>""".replace("JOBS", json.dumps(jobs))
    with tempfile.TemporaryDirectory() as folder:
        html = Path(folder) / "draw.html"
        html.write_text(page, "utf-8")
        dom = subprocess.run([CHROME, "--headless=new", "--disable-gpu", "--virtual-time-budget=10000", "--dump-dom", html.as_uri()],
                             capture_output=True, text=True, check=True).stdout
    done = json.loads(dom[dom.index("{"):dom.rindex("}") + 1])
    return {size: base64.b64decode(done[str(size)]) for size in sizes}


def ico(images):
    head, body = struct.pack("<HHH", 0, 1, len(images)), b""
    for size, data in images.items():
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), 6 + 16 * len(images) + len(body))
        body += data
    return head + body


png = draw(sorted({*TARGETS, 44, 50, 150, 512}))
(ICONS / "icon.png").write_bytes(png[512])
(ICONS / "icon.ico").write_bytes(ico({size: png[size] for size in TARGETS}))
for size in (16, 24, 32):
    (ICONS / f"tray-{size}.png").write_bytes(png[size])
for old in ASSETS.glob("*.png"):
    old.unlink()
for name, size in (("Square150x150Logo", 150), ("Square44x44Logo", 44), ("StoreLogo", 50)):
    (ASSETS / f"{name}.png").write_bytes(png[size])
# 3種類がそろっていないと、Windows はタスクバーやスタートで、アイコンの後ろに色の板を敷く。
for size in TARGETS:
    for form in ("", "_altform-unplated", "_altform-lightunplated"):
        (ASSETS / f"Square44x44Logo.targetsize-{size}{form}.png").write_bytes(png[size])
print(f"{len(list(ASSETS.glob('*.png')))} 枚を {ASSETS} に書いた")
