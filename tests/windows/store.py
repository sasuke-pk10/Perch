"""Store に載せる画像を撮る。画面は本物の Perch、エージェントは代役。

desktop.py の後に、同じ引数（出力先だけ別）で動かす。WSL への導入は済んでいる前提。
"""

import json
import shlex
import subprocess
import time
from ctypes import WINFUNCTYPE, Structure, byref, sizeof, wintypes

import desktop
from desktop import DISTRO, OUT, Perch, away, click, press, shot, until, user32, wsl
from playwright.sync_api import sync_playwright

PLAN = """# 請求書一覧のページ分割を直す

一覧が 1 万件を超えると、後ろのページほど遅くなります。位置の指定を番号から目印へ変えて、どのページも同じ速さで返します。

## 手順

1. 並び順に使う列へインデックスを加える
2. API に `cursor` を加える。これまでの `page` も残す
3. 一覧画面を `cursor` に切り替える
4. 途中で請求書が増えても、重複と抜けがないことをテストで確かめる

## 変えないもの

- 1 ページの件数と並び順
- `page` を使っている外部の呼び出し
"""

SCENES = {
    "web-shop": {
        "ask": [{"header": "保存先", "question": "カートの中身は、どこに保存しますか？", "multiSelect": False, "options": [
            {"label": "サーバー", "description": "ほかの端末でも続きから買える"},
            {"label": "ブラウザー", "description": "ログインしなくても使える"},
        ]}],
    },
    "billing-api": {"plan": PLAN},
    "report-batch": {"done": "月次帳票の集計を並列にしました。42件のテストがすべて通っています。"},
}

NOTE = """# 今日の作業

- web-shop      カートの保存
- billing-api   請求書一覧のページ分割
- report-batch  月次帳票の集計

## メモ

- 請求書一覧は、外部から page を指定する呼び出しが残っている
- 帳票の締めは月末の 18 時
"""


class Mode(Structure):
    _fields_ = [("name", wintypes.WCHAR * 32), ("versions", wintypes.WORD * 2), ("size", wintypes.WORD),
                ("extra", wintypes.WORD), ("fields", wintypes.DWORD), ("place", wintypes.BYTE * 16),
                ("looks", wintypes.SHORT * 5), ("form", wintypes.WCHAR * 32), ("pixels", wintypes.WORD),
                ("bits", wintypes.DWORD), ("width", wintypes.DWORD), ("height", wintypes.DWORD),
                ("rest", wintypes.DWORD * 10)]


def enlarge():
    for width, height in ((1366, 768), (1600, 900), (1920, 1080)):
        mode = Mode(fields=0x180000, width=width, height=height)
        mode.size = sizeof(mode)
        if user32.ChangeDisplaySettingsW(byref(mode), 0) == 0:
            time.sleep(2)
            break
    size = desktop.screen_size()
    assert size[0] >= 1366 and size[1] >= 768, f"画面を広げられない: {size}"
    print("画面", size)


def tuck_away():
    """CI の窓を写さない。"""
    overlay = user32.FindWindowW(None, "Perchlet")

    @WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        if window != overlay and user32.IsWindowVisible(window) and user32.GetWindowTextLengthW(window) and user32.GetWindowLongPtrW(window, -16) & 0x00020000:
            user32.ShowWindow(window, 7)
        return True

    user32.EnumWindows(look, 0)


def launch(name):
    small = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=7)
    script = rf"printf '\033]0;{name}\007'; claude scene:{name}"
    return subprocess.Popen(["conhost.exe", "wsl.exe", "-d", DISTRO, "--cd", f"~/{name}", "--exec", "bash", "-ic", script], startupinfo=small)


def calling(perch, count):
    until(lambda: perch.overlay.locator(".band .seat").count() == count, f"鳥が {count} 羽にならない")


def main(perch):
    source = subprocess.run(["wsl.exe", "-d", DISTRO, "--", "wslpath", "-u", str(desktop.FAKE.resolve()).replace("\\", "/")],
                            capture_output=True, encoding="utf-8").stdout.strip()
    wsl(f"mkdir -p {' '.join('~/' + name for name in SCENES)} && cp '{source}' ~/bin/claude && chmod +x ~/bin/claude")
    wsl(f"printf %s {shlex.quote(json.dumps(SCENES, ensure_ascii=False))} > ~/scenes.json")

    tuck_away()
    note = OUT.parent / "今日の作業.md"
    note.write_text(NOTE, encoding="utf-8")
    subprocess.Popen(["notepad.exe", str(note)])
    editor = until(lambda: desktop.window_titled("今日の作業"), "メモ帳が開かない")
    desktop.activate(editor)
    user32.ShowWindow(editor, 3)

    terminals = []
    try:
        for count, name in enumerate(("report-batch", "billing-api"), 1):
            terminals.append(launch(name))
            calling(perch, count)
            time.sleep(3)
        away()
        terminals.append(launch("web-shop"))
        until(lambda: "質問" in perch.overlay.locator(".band").inner_text(), "質問で帯が伸びない")
        desktop.activate(editor)
        user32.ShowWindow(editor, 3)
        # 3羽目が飛んできてとまるまで待つ。
        time.sleep(1.5)
        desktop.assert_band_on_top(perch)
        shot("1-知らせ")
        calling(perch, 3)
        perch.open_list()
        time.sleep(0.5)
        shot("2-一覧")
        rows = perch.overlay.locator(".list")
        click(*perch.spot(rows.get_by_text("カートの中身は")))
        until(lambda: rows.get_by_role("button", name="ブラウザー").count(), "質問が開かない")
        time.sleep(0.8)
        shot("3-質問")
        click(*perch.spot(rows.get_by_text("billing-api")))
        until(lambda: rows.get_by_role("button", name="全文").count(), "計画が開かない")
        time.sleep(0.8)
        click(*perch.spot(perch.overlay.locator(".list").get_by_role("button", name="全文")))
        until(lambda: perch.overlay.locator(".peek").count(), "Peek が開かない")
        time.sleep(0.8)
        shot("4-計画")
        press(0x1B)
    finally:
        for terminal in terminals:
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(terminal.pid)], capture_output=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    enlarge()
    with sync_playwright() as playwright:
        perch = Perch(playwright)
        try:
            main(perch)
        except Exception:
            shot("失敗")
            raise
        finally:
            perch.kill()
