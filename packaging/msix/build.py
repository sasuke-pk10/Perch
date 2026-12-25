#!/usr/bin/env python3
"""Mac で MSIX を作る。追加の道具は要らない。署名は Store が行うので、ここではしない。

使い方: python3 build.py <Perch.exe と resources.pri と resources のあるフォルダー> <出力する .msix か、置くフォルダー>

フォルダーを渡すと、版ごとに残せるように Perchlet-v<版>-store-x64.msix という名前で置く。

同じ入力からは同じファイルができる。CI は同じ手順で作ったものを Windows に導入して確かめるので、
SHA-256 が一致すれば、手元のものも確かめたものと同じ中身だと分かる。
"""

import base64
import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape, quoteattr

HERE = Path(__file__).resolve().parent
BLOCK = 64 * 1024
TYPES = {"exe": "application/x-msdownload", "png": "image/png", "xml": "application/vnd.ms-appx.manifest+xml"}


def app_version():
    return re.search(r'^version = "(\d+\.\d+\.\d+)"', (HERE.parent.parent / "Cargo.toml").read_text("utf-8"), re.M)[1]


def manifest():
    identity = json.loads((HERE / "identity.json").read_text("utf-8"))
    text = (HERE / "AppxManifest.xml").read_text("utf-8")
    for name, value in {**identity, "version": f"{app_version()}.0"}.items():
        text = text.replace("{{" + name + "}}", escape(value, {'"': "&quot;"}))
    assert "{{" not in re.sub(r"<!--.*?-->", "", text, flags=re.S), "埋まっていない項目がある"
    return text.encode()


def block_map(files):
    """Windows が中身を確かめるための、64KB ごとのハッシュの一覧。"""
    lines = ['<?xml version="1.0" encoding="UTF-8" standalone="no"?>',
             '<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">']
    for name, data in files.items():
        windows_name = quoteattr(name.replace("/", "\\"))
        lines.append(f'<File Name={windows_name} Size="{len(data)}" LfhSize="{30 + len(name.encode())}">')
        for at in range(0, len(data), BLOCK):
            digest = base64.b64encode(hashlib.sha256(data[at:at + BLOCK]).digest()).decode()
            lines.append(f'<Block Hash="{digest}"/>')
        lines.append("</File>")
    return "".join([*lines, "</BlockMap>"]).encode()


def content_types(files):
    lines = ['<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
             '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">']
    lines += [f'<Default Extension="{ending}" ContentType="{kind}"/>' for ending, kind in TYPES.items()]
    lines += [f'<Override PartName={quoteattr("/" + name)} ContentType="application/octet-stream"/>'
              for name in files if name.rsplit(".", 1)[-1] not in TYPES]
    lines += ['<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/>', "</Types>"]
    return "".join(lines).encode()


def main(source, target):
    if target.is_dir():
        target /= f"Perchlet-v{app_version()}-store-x64.msix"
    files = {"Perch.exe": (source / "Perch.exe").read_bytes()}
    assert files["Perch.exe"][:2] == b"MZ", "Perch.exe が Windows の実行ファイルでない"
    for name in ("perch-aarch64", "perch-x86_64"):
        files[f"resources/{name}"] = (source / "resources" / name).read_bytes()
        assert files[f"resources/{name}"][:4] == b"\x7fELF", f"{name} が Linux の実行ファイルでない"
    files["resources.pri"] = (source / "resources.pri").read_bytes()
    for path in sorted((HERE / "Assets").glob("*.png")):
        files[f"Assets/{path.name}"] = path.read_bytes()
    files["AppxManifest.xml"] = manifest()
    parts = {**files, "AppxBlockMap.xml": block_map(files), "[Content_Types].xml": content_types(files)}
    with zipfile.ZipFile(target, "w", zipfile.ZIP_STORED) as package:
        for name, data in parts.items():
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.create_system = 0
            package.writestr(entry, data)
    data = target.read_bytes()
    print(f"{target} {len(data) / 1e6:.1f}MB SHA-256 {hashlib.sha256(data).hexdigest()}")


main(Path(sys.argv[1]), Path(sys.argv[2]))
