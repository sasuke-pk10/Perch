"""MSIX を作る。署名はしない（Store が行う）。

使い方: python build.py <Perch.exe のあるフォルダー> <出力する .msix>
"""

import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from xml.sax.saxutils import escape

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
source, target = Path(sys.argv[1]), Path(sys.argv[2])
version = re.search(r'^version = "(\d+\.\d+\.\d+)"', (ROOT / "app/Cargo.toml").read_text("utf-8"), re.M)[1]
values = {
    # 予約前の仮の値。このまま Store へは出せない。
    "name": os.environ.get("MSIX_NAME", "Perch.Preview"),
    "publisher": os.environ.get("MSIX_PUBLISHER", "CN=Perch Preview"),
    "publisher_name": os.environ.get("MSIX_PUBLISHER_NAME", "Perch Preview"),
    "version": f"{version}.0",
}

with tempfile.TemporaryDirectory() as work:
    work = Path(work)
    shutil.copy(source / "Perch.exe", work)
    shutil.copytree(source / "resources", work / "resources")
    for name in ("perch-x86_64", "perch-aarch64"):
        assert (work / "resources" / name).stat().st_size > 100_000, f"{name} が同梱されていない"
    (work / "Assets").mkdir()
    icon = Image.open(ROOT / "app/icons/icon.png").convert("RGBA")
    for name, size in {
        "StoreLogo": 50,
        "Square150x150Logo": 150,
        "Square44x44Logo": 44,
        "Square44x44Logo.targetsize-48_altform-unplated": 48,
    }.items():
        icon.resize((size, size), Image.LANCZOS).save(work / "Assets" / f"{name}.png")
    manifest = (HERE / "AppxManifest.xml").read_text("utf-8")
    for name, value in values.items():
        manifest = manifest.replace("{{" + name + "}}", escape(value, {'"': "&quot;"}))
    (work / "AppxManifest.xml").write_text(manifest, "utf-8")

    def tool(name):
        found = sorted(glob.glob(rf"C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\{name}"))
        assert found, f"{name} がない。Windows SDK を入れてください"
        return found[-1]

    # 大きさ違いのアイコンは、索引を作らないと使われない。
    config = work.parent / f"{work.name}.priconfig.xml"
    subprocess.run([tool("makepri.exe"), "createconfig", "/cf", config, "/dq", "ja-JP", "/o"], check=True)
    subprocess.run([tool("makepri.exe"), "new", "/pr", work, "/cf", config, "/of", work / "resources.pri", "/o"], check=True)
    config.unlink()
    subprocess.run([tool("makeappx.exe"), "pack", "/d", work, "/p", target, "/o"], check=True)
print(f"{target} {target.stat().st_size / 1e6:.1f}MB 版 {version}")
