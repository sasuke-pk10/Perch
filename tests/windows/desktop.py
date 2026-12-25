"""本物の Windows デスクトップと WSL で、Perch を最初から最後まで動かす。

画面の中身は WebView2 の開発者用の口から読み、操作は本物のマウスとキーボードの入力で行う。
使い方: python desktop.py <Perch.exe> <代役の CLI> <画像の出力先>
"""

import ctypes
import json
import os
import re
import subprocess
import sys
import time
import traceback
from ctypes import wintypes
from pathlib import Path

from PIL import ImageGrab
from playwright.sync_api import sync_playwright

PERCH, FAKE, OUT = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
DISTRO = "Ubuntu-24.04"
user32 = ctypes.windll.user32
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
results = []


# ---- Windows の操作 ----


class Input(ctypes.Structure):
    class _Union(ctypes.Union):
        class Mouse(ctypes.Structure):
            _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG), ("data", wintypes.DWORD),
                        ("flags", wintypes.DWORD), ("time", wintypes.DWORD), ("extra", ctypes.c_void_p)]

        class Key(ctypes.Structure):
            _fields_ = [("vk", wintypes.WORD), ("scan", wintypes.WORD), ("flags", wintypes.DWORD),
                        ("time", wintypes.DWORD), ("extra", ctypes.c_void_p)]

        _fields_ = [("mouse", Mouse), ("key", Key)]

    _fields_ = [("type", wintypes.DWORD), ("value", _Union)]


def send(*inputs):
    array = (Input * len(inputs))(*inputs)
    assert user32.SendInput(len(inputs), array, ctypes.sizeof(Input)) == len(inputs), "入力を送れない"


def move(x, y):
    # 実際の手の動きのように、少しずつ近づける。
    at = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(at))
    for step in range(1, 9):
        user32.SetCursorPos(int(at.x + (x - at.x) * step / 8), int(at.y + (y - at.y) * step / 8))
        time.sleep(0.015)
    # 右クリックのメニューの後は、前とまったく同じ点へ飛ぶと画面に知らせが届かない。手で動かせば、必ず隣の点を通る。
    for near in (2, 1, 0):
        user32.SetCursorPos(int(x) - near, int(y))
        time.sleep(0.01)


def button(flag):
    event = Input(type=0)
    event.value.mouse.flags = flag
    send(event)
    time.sleep(0.03)


def click(x, y, flags=(0x0002, 0x0004)):
    move(x, y)
    time.sleep(0.1)
    for flag in flags:
        button(flag)


def press(vk):
    for flags in (0, 2):
        event = Input(type=1)
        event.value.key.vk, event.value.key.flags = vk, flags
        send(event)


def press_with_windows_key(vk):
    for key, flags in ((0x5B, 0), (vk, 0), (vk, 2), (0x5B, 2)):
        event = Input(type=1)
        event.value.key.vk, event.value.key.flags = key, flags
        send(event)


def write(text):
    for char in text:
        for flags in (4, 6):
            event = Input(type=1)
            event.value.key.scan, event.value.key.flags = ord(char), flags
            send(event)
        time.sleep(0.02)


def front():
    window = user32.GetForegroundWindow()
    title, name = ctypes.create_unicode_buffer(300), ctypes.create_unicode_buffer(300)
    user32.GetWindowTextW(window, title, 300)
    user32.GetClassNameW(window, name, 300)
    return window, title.value or name.value


def window_titled(word):
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        title = ctypes.create_unicode_buffer(300)
        user32.GetWindowTextW(window, title, 300)
        if word in title.value and user32.IsWindowVisible(window):
            found.append(window)
        return True

    user32.EnumWindows(look, 0)
    return found[0] if found else None


def activate(window):
    # 前面を変える許可を得るために、何もしないキーを一度押す。
    press(0x87)
    user32.ShowWindow(window, 9)
    user32.SetForegroundWindow(window)
    until(lambda: front()[0] == window, "窓を前に出せない")
    time.sleep(0.3)


# ---- 確認の道具 ----


def until(check, what, seconds=15):
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            value = check()
            if value:
                return value
        except Exception as error:  # 画面の読み込み中など
            value = error
        time.sleep(0.1)
    raise AssertionError(f"{what}（最後の値: {value!r}）")


def shot(name):
    ImageGrab.grab(all_screens=True).save(OUT / f"{name}.png")


def check(name):
    def run(test):
        started = time.time()
        try:
            detail = test()
            results.append((True, name))
            print(f"合格 {name} ({time.time() - started:.1f}秒) {detail or ''}", flush=True)
        except Exception as error:
            results.append((False, name))
            print(f"不合格 {name}: {error}\n{traceback.format_exc(limit=-3)}", flush=True)
            shot(f"失敗-{len(results):02}")

    return run


def wsl(script, check=True):
    done = subprocess.run(["wsl.exe", "-d", DISTRO, "--exec", "bash", "-c", script], capture_output=True, encoding="utf-8")
    assert not check or done.returncode == 0, done.stderr + done.stdout
    return done.stdout


def running():
    done = subprocess.run(["wsl.exe", "--list", "--running", "--quiet"], capture_output=True, env={**os.environ, "WSL_UTF8": "1"})
    return DISTRO in done.stdout.decode("utf-8", "replace")


class Perch:
    def __init__(self, playwright):
        self.playwright = playwright
        # 画面を読むための口は、この CI の中だけでポリシーを使って開ける。環境変数の指定は効かない。
        subprocess.run(["reg", "add", r"HKLM\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments",
                        "/v", "Perch.exe", "/t", "REG_SZ", "/d", "--remote-debugging-port=9222", "/f"], check=True)
        self.start()

    def start(self):
        self.process = subprocess.Popen([PERCH])
        self.browser = until(lambda: self.playwright.chromium.connect_over_cdp("http://127.0.0.1:9222"), "Perch の画面につながらない", 30)
        self.pulse = self.browser.new_browser_cdp_session()

    def page(self, name):
        def look():
            # やり取りをしないと、後から開いた窓の知らせを受け取れない。
            self.pulse.send("Browser.getVersion")
            pages = [page for context in self.browser.contexts for page in context.pages]
            found = next((page for page in pages if name in page.url), None)
            assert found, [page.url for page in pages]
            return found

        return until(look, f"{name} がない")

    @property
    def overlay(self):
        return self.page("overlay.html")

    def kill(self):
        subprocess.run(["taskkill", "/F", "/PID", str(self.process.pid)], capture_output=True)
        self.process.wait()

    def spot(self, locator):
        """要素の中心の、画面での位置。"""
        box = until(lambda: locator.first.bounding_box(), f"{locator} が見えない")
        ratio = locator.page.evaluate("devicePixelRatio")
        left, top, *_ = area_of(user32.FindWindowW(None, "Perchlet"))
        return left + (box["x"] + box["width"] / 2) * ratio, top + (box["y"] + box["height"] / 2) * ratio

    def open_list(self):
        away()
        until(lambda: self.overlay.locator(".list").count() == 0, "一覧が閉じない")
        move(*self.spot(self.overlay.locator(".band")))
        until(lambda: self.overlay.locator(".list").count() == 1, "カーソルを乗せても一覧が開かない")
        time.sleep(0.5)

    def flick(self, name, rest=1.5):
        """鳥をつまんで下へ払い、引っ込める。いた所の中心を返す。rest はもぐるのを待つ時間。"""
        x, y = self.spot(self.overlay.locator(".band .seat"))
        move(x, y)
        button(0x0002)
        for step in range(1, 13):
            user32.SetCursorPos(int(x), int(y) + step)
            time.sleep(0.02)
        shot(name)
        button(0x0004)
        until(lambda: self.overlay.locator(".band.under .peep").count(), "引っ込まない", 3)
        away()
        time.sleep(rest)
        return x, y

    def tidy(self):
        """届いている完了があれば、一覧から1件ずつ片付ける。"""
        if not self.overlay.locator(".band .count").count():
            return
        self.open_list()
        rows, button = self.overlay.locator(".list article"), self.overlay.get_by_role("button", name="片付ける")
        while left := rows.count():
            if not button.count():
                click(*self.spot(self.overlay.locator(".list .head")))
            click(*self.spot(button))
            until(lambda: rows.count() < left, "片付かない")
        until(lambda: self.overlay.locator(".list").count() == 0, "空の一覧が残る", 3)
        away()


user32.WindowFromPoint.argtypes, user32.WindowFromPoint.restype = [wintypes.POINT], wintypes.HWND


def under(x, y):
    """この位置のクリックを受ける窓。"""
    return user32.GetAncestor(user32.WindowFromPoint(wintypes.POINT(int(x), int(y))), 2)


user32.GetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetWindowLongPtrW.restype = ctypes.c_ssize_t
user32.SetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_ssize_t]


def area_of(window):
    rect = wintypes.RECT()
    user32.GetWindowRect(window, ctypes.byref(rect))
    return rect.left, rect.top, rect.right, rect.bottom


def screen_size():
    return user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)


def set_auto_hide(on):
    class Bar(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("window", wintypes.HWND), ("message", wintypes.UINT),
                    ("edge", wintypes.UINT), ("rect", wintypes.RECT), ("param", wintypes.LPARAM)]

    bar = Bar(window=user32.FindWindowW("Shell_TrayWnd", None), param=1 if on else 2)
    bar.size = ctypes.sizeof(bar)
    ctypes.windll.shell32.SHAppBarMessage(10, ctypes.byref(bar))


def assert_band_on_top(perch):
    overlay = user32.FindWindowW(None, "Perchlet")

    def whole():
        box = perch.overlay.locator(".band").bounding_box()
        ratio = perch.overlay.evaluate("devicePixelRatio")
        left, top, *_ = area_of(overlay)
        y = top + (box["y"] + box["height"] / 2) * ratio
        ends = [left + (box["x"] + 3) * ratio, left + (box["x"] + box["width"] - 3) * ratio]
        tops = [under(x, y) for x in ends]
        assert tops == [overlay, overlay], f"帯 {ends} の上にあるのは {tops}、Perch は {overlay}"
        return True

    until(whole, "帯が隠れているか、欠けている", 5)


def away():
    move(300, 200)
    time.sleep(0.1)


def item(perch, text):
    return until(lambda: perch.overlay.locator(".list, .peek").get_by_text(text).count() > 0, f"「{text}」が一覧に出ない")


def main(perch):
    settings = perch.page("settings.html")

    @check("最初の起動で設定画面が開き、WSL へ入れられる")
    def _():
        # 使っていない WSL は自分で止まる。Perch は起こさず「停止中」と示し、そのままでも入れられる。
        settings.get_by_text(re.compile("^(まだ入っていません|停止中)$")).first.wait_for(timeout=30000)
        shot("01-設定")
        settings.get_by_role("button", name="入れる", exact=True).first.click()
        settings.get_by_text("入れました").wait_for(timeout=30000)
        assert "Perch" in wsl("cat ~/.bashrc")
        shot("02-導入後")

    source = subprocess.run(["wsl.exe", "-d", DISTRO, "--", "wslpath", "-u", str(FAKE).replace("\\", "/")], capture_output=True, encoding="utf-8").stdout.strip()
    wsl(f"mkdir -p ~/bin ~/shop && cp '{source}' ~/bin/claude && chmod +x ~/bin/claude && echo 'PATH=$HOME/bin:$PATH' >> ~/.bashrc")
    assert "claude" in wsl("bash -ic 'type claude'"), "代役を用意できない"
    user32.PostMessageW(window_titled("Perchlet の設定"), 0x0010, 0, 0)
    until(lambda: not window_titled("Perchlet の設定"), "設定の窓が閉じない")
    # WSL が初めて動く時に開く案内は、ほかの窓に重なる。
    welcome = window_titled("Windows Subsystem for Linux")
    if welcome:
        user32.PostMessageW(welcome, 0x0010, 0, 0)

    subprocess.Popen(["notepad.exe"])
    editor = until(lambda: window_titled("Notepad"), "メモ帳が開かない")
    terminal_process = subprocess.Popen(
        ["conhost.exe", "wsl.exe", "-d", DISTRO, "--cd", "~/shop", "--exec", "bash", "-ic", r"printf '\033]0;shop\007'; claude; exec bash"]
    )
    terminal = until(lambda: next((w for w in map(window_titled, ("shop", "conhost", "claude")) if w), None), "ターミナルが開かない")

    def type_in_terminal(text):
        activate(terminal)
        write(text)
        press(0x0D)
        time.sleep(0.2)
        activate(editor)

    @check("CLI を起動すると、帯に鳥が現れる")
    def _():
        started = time.time()
        until(lambda: perch.overlay.locator(".band .seat").count() == 1, "鳥が現れない")
        took = time.time() - started
        # 飛んできてとまるまで待つ。
        time.sleep(1.5)
        shot("03-稼働中")
        x, y = perch.spot(perch.overlay.locator(".band"))
        tray = wintypes.RECT()
        user32.GetWindowRect(user32.FindWindowExW(user32.FindWindowW("Shell_TrayWnd", None), None, "TrayNotifyWnd", None), ctypes.byref(tray))
        # タスクバーに覆われないことを後で確かめるので、縁でなく中にいる必要がある。
        assert x < tray.left and tray.top < y < tray.bottom, f"帯 {x},{y} 通知領域 {tray.left},{tray.top}"
        return f"起動から {took:.1f}秒以内"

    if not results[-1][0]:
        raise AssertionError("CLI とつながらないので、続きは確かめられない")

    @check("質問が届くと帯が伸びて知らせ、作業中の窓からフォーカスを奪わない")
    def _():
        away()
        type_in_terminal("ask")
        until(lambda: "質問" in perch.overlay.locator(".band").inner_text(), "帯が伸びない")
        time.sleep(0.6)
        shot("04-質問の知らせ")
        assert front()[0] == editor, front()

    @check("カーソルを乗せると一覧が開き、選択肢を押すと CLI に届く")
    def _():
        perch.open_list()
        shot("05-一覧")
        assert front()[0] == editor, front()
        click(*perch.spot(perch.overlay.get_by_role("button", name="ぶどう")))
        until(lambda: perch.overlay.locator(".told").get_by_text("届きました").count(), "届いたと出ない")
        time.sleep(0.9)
        shot("06-返答後")
        assert perch.overlay.locator(".told").get_by_text("ぶどう").count(), "何と答えたかを読む前に消えた"
        until(lambda: perch.overlay.get_by_text("回答: ぶどう").count(), "返答が届かない")
        assert front()[0] == editor, front()
        away()
        until(lambda: perch.overlay.locator(".list").count() == 0, "答えた後に完了が届くと、一覧が閉じない", 4)

    @check("入力欄に日本語を書いて返答でき、終わると作業中の窓へ戻る")
    def _():
        type_in_terminal("ask")
        until(lambda: perch.overlay.get_by_text("好きな果物は？").count() or perch.overlay.locator(".count.calling").count(), "質問が届かない")
        perch.open_list()
        click(*perch.spot(perch.overlay.locator(".list textarea")))
        until(lambda: front()[0] != editor, "入力欄を押してもフォーカスが移らない", 3)
        write("みかんがいい")
        until(lambda: perch.overlay.locator(".list textarea").first.input_value() == "みかんがいい", "文字が入らない", 3)
        shot("07-入力中")
        press(0x0D)
        until(lambda: perch.overlay.get_by_text("回答: みかんがいい").count(), "返答が届かない")
        until(lambda: front()[0] == editor, "作業中の窓へ戻らない", 3)

    @check("見えていない部分のクリックは、後ろの窓に届く")
    def _():
        away()
        time.sleep(0.8)
        # 端末と重ならず、Perch の透明な窓だけが上にある場所へ置く。
        user32.SetWindowPos(terminal, 0, 20, 300, 700, 380, 0x0010)
        user32.SetWindowPos(editor, 0, 450, 10, 500, 260, 0x0010)
        activate(terminal)
        x, y = 700, 150
        root = under(x, y)
        assert root == editor, f"後ろの窓でなく {root} がクリックを受ける"
        click(x, y)
        until(lambda: front()[0] == editor, "後ろの窓に届かない", 3)

    @check("計画を Peek で読み、理由を添えて差し戻せる")
    def _():
        type_in_terminal("plan")
        until(lambda: perch.overlay.locator(".count.calling").count(), "計画が届かない")
        perch.open_list()
        shot("08-計画の一覧")
        click(*perch.spot(perch.overlay.locator(".list").get_by_role("button", name="全文")))
        until(lambda: perch.overlay.locator(".peek").count(), "Peek が開かない")
        time.sleep(0.6)
        shot("09-Peek")
        click(*perch.spot(perch.overlay.locator(".peek textarea")))
        write("手順を減らして")
        press(0x0D)
        until(lambda: perch.overlay.locator(".peek, .list").count() == 0, "返答しても閉じない")
        until(lambda: perch.overlay.locator(".count:not(.calling)").count(), "差し戻しが届かない")
        perch.open_list()
        item(perch, "差し戻し: 手順を減らして")

    @check("端末へのジャンプで、CLI を動かしている窓が前に出る")
    def _():
        perch.open_list()
        click(*perch.spot(perch.overlay.locator(".list").get_by_role("button", name="ターミナル")))
        until(lambda: front()[0] == terminal, "端末が前に出ない", 3)

    @check("タスクバーを押しても、帯は上に残る")
    def _():
        away()
        time.sleep(0.6)
        bar = wintypes.RECT()
        user32.GetWindowRect(user32.FindWindowW("Shell_TrayWnd", None), ctypes.byref(bar))
        click(bar.left + 40, (bar.top + bar.bottom) // 2)
        time.sleep(1)
        shot("10-タスクバーを押した後")
        assert_band_on_top(perch)
        press(0x1B)

    @check("すべての窓を最小化しても、デスクトップを表示しても、帯は残る")
    def _():
        for key in "MD":
            activate(editor)
            press_with_windows_key(ord(key))
            until(lambda: front()[0] != editor, f"Win+{key} が効かない", 5)
            time.sleep(1)
            shot(f"14-Win+{key}")
            assert_band_on_top(perch)
        activate(editor)

    @check("Perch を強制終了しても CLI は動き続け、開き直すと未処理が残っている")
    def _():
        type_in_terminal("ask")
        until(lambda: perch.overlay.locator(".count.calling").count(), "質問が届かない")
        perch.kill()
        until(lambda: "perch bridge" not in wsl("ps -ef"), "bridge が残っている")
        assert "claude" in wsl("ps -ef")
        perch.start()
        until(lambda: perch.overlay.locator(".count.calling").count(), "未処理が戻らない")
        # 開き直した後は窓の記録がないので、題名から探す。
        activate(editor)
        perch.open_list()
        click(*perch.spot(perch.overlay.locator(".list").get_by_role("button", name="ターミナル")))
        until(lambda: front()[0] == terminal, "開き直した後、端末が前に出ない", 3)
        perch.open_list()
        click(*perch.spot(perch.overlay.get_by_role("button", name="りんご")))
        until(lambda: perch.overlay.get_by_text("回答: りんご").count(), "返答が届かない")
        shot("11-再起動後")

    @check("タスクバーを自動的に隠す設定では、最大化した窓の上に帯が残り、全画面の時は消える")
    def _():
        hidden = lambda: perch.overlay.locator(".slot.hidden").count()
        style = user32.GetWindowLongPtrW(editor, -16)
        set_auto_hide(True)
        try:
            activate(editor)
            user32.ShowWindow(editor, 3)
            time.sleep(1.5)
            shot("13-自動的に隠す設定で最大化")
            assert not hidden(), "最大化した窓で帯が消えた"
            user32.SetWindowLongPtrW(editor, -16, style & ~0x00C40000 | 0x01000000)
            user32.SetWindowPos(editor, 0, 0, 0, *screen_size(), 0x0020)
            until(hidden, "全画面でも帯が残る", 3)
        finally:
            user32.SetWindowLongPtrW(editor, -16, style)
            user32.ShowWindow(editor, 9)
            user32.SetWindowPos(editor, 0, 450, 10, 500, 260, 0x0030)
            set_auto_hide(False)
        until(lambda: not hidden(), "全画面を終えても帯が戻らない", 3)

    @check("全画面の間に届いた質問は、全画面を終えた時に知らせる")
    def _():
        hidden = lambda: perch.overlay.locator(".slot.hidden").count()
        said = lambda: "質問" in perch.overlay.locator(".live[role=status]").text_content()
        style = user32.GetWindowLongPtrW(editor, -16)
        activate(editor)
        try:
            user32.SetWindowLongPtrW(editor, -16, style & ~0x00C40000)
            user32.SetWindowPos(editor, 0, 0, 0, *screen_size(), 0x0020)
            until(hidden, "全画面でも帯が残る", 3)
            # 全画面のままにするため、端末は前に出さずに文字だけ送る。
            for char in "ask\r":
                user32.PostMessageW(terminal, 0x0102, ord(char), 0)
            until(lambda: perch.overlay.locator(".count.calling").count(), "質問が届かない")
            time.sleep(4)
            assert hidden() and not said(), "見えない間に知らせた"
        finally:
            user32.SetWindowLongPtrW(editor, -16, style)
            user32.SetWindowPos(editor, 0, 450, 10, 500, 260, 0x0030)
        until(said, "全画面を終えても知らせない", 3)
        time.sleep(0.7)
        shot("13-全画面を終えて知らせる")
        assert_band_on_top(perch)
        perch.open_list()
        click(*perch.spot(perch.overlay.get_by_role("button", name="ぶどう")))
        until(lambda: perch.overlay.get_by_text("回答: ぶどう").count(), "返答が届かない")
        away()

    @check("エクスプローラーを再起動しても、帯が戻る")
    def _():
        old = user32.FindWindowW("Shell_TrayWnd", None)
        subprocess.run(["taskkill", "/F", "/IM", "explorer.exe"], capture_output=True)
        time.sleep(2)
        if not user32.FindWindowW("Shell_TrayWnd", None):
            subprocess.Popen(["explorer.exe"])
        until(lambda: user32.FindWindowW("Shell_TrayWnd", None) not in (0, None, old), "タスクバーが戻らない", 30)
        time.sleep(4)
        shot("12-エクスプローラー再起動後")
        assert_band_on_top(perch)

    @check("帯を右クリックするとメニューが出て、閉じると作業中の窓へ戻る。更新の確認は設定で開く")
    def _():
        menu = lambda: user32.FindWindowW("#32768", None)
        activate(editor)
        away()
        until(lambda: perch.overlay.locator(".list").count() == 0, "一覧が閉じない")
        click(*perch.spot(perch.overlay.locator(".band")), (0x0008, 0x0010))
        until(menu, "メニューが出ない", 5)
        time.sleep(0.3)
        shot("15-右クリック")
        press(0x1B)
        until(lambda: not menu(), "メニューが閉じない", 3)
        until(lambda: front()[0] == editor, "作業中の窓へ戻らない", 3)
        perch.open_list()
        away()
        until(lambda: perch.overlay.locator(".list").count() == 0, "一覧が閉じない")
        click(*perch.spot(perch.overlay.locator(".band")), (0x0008, 0x0010))
        until(menu, "2度目のメニューが出ない", 5)
        for key in (0x28, 0x28, 0x0D):
            press(key)
            time.sleep(0.15)
        until(lambda: window_titled("Perchlet の設定"), "設定が開かない")
        page = perch.page("settings.html")
        page.get_by_text("ここからは更新できません").wait_for(timeout=5000)
        assert page.get_by_text("ここからは更新できません").bounding_box()["y"] < page.evaluate("innerHeight"), "更新の欄まで動かない"
        until(lambda: front()[0] == window_titled("Perchlet の設定"), "設定が前に出ない", 3)
        shot("16-更新の確認")
        user32.PostMessageW(window_titled("Perchlet の設定"), 0x0010, 0, 0)
        until(lambda: not window_titled("Perchlet の設定"), "設定の窓が閉じない")
        until(lambda: front()[0] == editor, "設定を閉じても、作業中の窓へ戻らない", 3)

    @check("下へ払うと引っ込み、後ろを押せる。知らせると飛び出してまた引っ込み、頭を押すと戻る")
    def _():
        band = lambda: perch.overlay.locator(".band")
        hidden = lambda: perch.overlay.locator(".band.under .peep").count()
        activate(editor)
        away()
        until(lambda: perch.overlay.locator(".list").count() == 0, "一覧が閉じない")
        x, y = perch.flick("17-下へ引く")
        shot("18-引っ込んだ")
        overlay = user32.FindWindowW(None, "Perchlet")
        assert under(x, y) != overlay, "引っ込んだのに、いた所のクリックを受ける"
        head = perch.spot(perch.overlay.locator(".peep"))
        assert under(*head) == overlay, "のぞいている頭が押せない"
        move(*head)
        time.sleep(0.6)
        assert not perch.overlay.locator(".list").count(), "頭に乗せただけで一覧が開く"
        away()
        type_in_terminal("ask")
        until(lambda: "質問" in band().inner_text() and not hidden(), "飛び出して知らせない")
        time.sleep(0.8)
        shot("19-飛び出して知らせる")
        assert_band_on_top(perch)
        until(hidden, "知らせた後に引っ込まない", 6)
        time.sleep(1.5)
        assert front()[0] == editor, front()
        click(*perch.spot(perch.overlay.locator(".peep")))
        until(lambda: not hidden(), "頭を押しても戻らない", 3)
        time.sleep(1)
        shot("20-戻った")
        assert_band_on_top(perch)
        assert front()[0] == editor, front()
        # 間違えて払っても、もぐっている途中で戻せる。
        perch.flick("20-すぐに戻す", rest=0.2)
        click(*perch.spot(perch.overlay.locator(".peep")))
        until(lambda: not hidden(), "払ってすぐ頭を押しても戻らない", 3)
        time.sleep(1)
        # 後の「片付ける」の確認に、完了を1件残す。
        perch.open_list()
        click(*perch.spot(perch.overlay.get_by_role("button", name="ぶどう")))
        until(lambda: perch.overlay.get_by_text("回答: ぶどう").count(), "返答が届かない")
        away()

    def tuck_from_menu(spot, there, name):
        """右クリックのメニューで引っ込めるか呼び戻し、引っ込んでいる数が there になるまで待つ。"""
        away()
        until(lambda: perch.overlay.locator(".list").count() == 0, "一覧が閉じない")
        click(*perch.spot(perch.overlay.locator(spot)), (0x0008, 0x0010))
        until(lambda: user32.FindWindowW("#32768", None), "メニューが出ない", 5)
        time.sleep(0.3)
        shot(name)
        for key in (0x28, 0x28, 0x28, 0x0D):
            press(key)
            time.sleep(0.15)
        away()
        until(lambda: perch.overlay.locator(".band.under").count() == there, "メニューが効かない", 5)
        time.sleep(1.5)

    @check("メニューからも引っ込めて、呼び戻せる")
    def _():
        for spot, there in (".band", 1), (".peep", 0):
            tuck_from_menu(spot, there, f"21-引っ込めるメニュー-{there}")
            until(lambda: front()[0] == editor, "作業中の窓へ戻らない", 3)

    @check("起動中にもう一度起動すると、設定が前に出る。閉じても最小化しても、作業中の窓へ戻る")
    def _():
        title = "Perchlet の設定"

        def launch():
            activate(editor)
            press_with_windows_key(0x52)
            until(lambda: front()[0] != editor, "起動の入力欄が出ない", 5)
            time.sleep(0.5)
            write(str(Path(PERCH).resolve()))
            press(0x0D)
            until(lambda: window_titled(title), "設定が開かない")
            time.sleep(1)
            assert front()[1] == title, f"設定が前に出ない: {front()}"

        launch()
        user32.PostMessageW(window_titled(title), 0x0010, 0, 0)
        until(lambda: not window_titled(title), "設定の窓が閉じない")
        time.sleep(0.5)
        assert front()[0] == editor, f"閉じた後、作業中の窓へ戻らない: {front()}"
        launch()
        user32.ShowWindow(window_titled(title), 6)
        time.sleep(1)
        assert front()[0] == editor, f"最小化した後、作業中の窓へ戻らない: {front()}"
        user32.PostMessageW(window_titled(title), 0x0010, 0, 0)
        until(lambda: not window_titled(title), "最小化した設定の窓が閉じない")

    @check("完了を片付けると一覧から消え、最後の1件で一覧が閉じる")
    def _():
        assert perch.overlay.locator(".band .count:not(.calling)").count(), "片付けるものがない"
        perch.tidy()
        assert not perch.overlay.locator(".band .count").count(), "件数が残っている"

    @check("すべての CLI が終わると、WSL は自分で止まる")
    def _():
        assert running()
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(terminal_process.pid)], capture_output=True)
        started = time.time()
        until(lambda: perch.overlay.locator(".band .seat").count() == 0, "鳥が残っている")
        try:
            until(lambda: not running(), "WSL が動き続けている", 150)
        except AssertionError:
            print(wsl("ps -eo pid,ppid,etime,args"), flush=True)
            print(subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='wsl.exe'\" | % { \"$($_.ProcessId) $($_.ParentProcessId) $($_.CommandLine)\" }"], capture_output=True, encoding="utf-8").stdout, flush=True)
            raise
        return f"{time.time() - started:.0f}秒"

    @check("CLI が1つもない間は何も出さず、クリックも受けない")
    def _():
        until(lambda: perch.overlay.locator(".band.vacant").count(), "帯が残っている", 5)
        time.sleep(1)
        shot("22-鳥がいない")
        overlay = user32.FindWindowW(None, "Perchlet")
        box = perch.overlay.locator(".band").bounding_box()
        ratio = perch.overlay.evaluate("devicePixelRatio")
        left, top, *_ = area_of(overlay)
        for part in (0.2, 0.5, 0.8):
            x, y = left + (box["x"] + box["width"] * part) * ratio, top + (box["y"] + box["height"] / 2) * ratio
            assert under(x, y) != overlay, f"何も見えない {x},{y} のクリックを受ける"


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        perch = Perch(playwright)
        try:
            main(perch)
        except Exception as error:
            results.append((False, "途中で止まった"))
            print(f"途中で止まった: {error}\n{traceback.format_exc()}", flush=True)
            shot("途中で止まった")
        perch.kill()

    failed = [name for passed, name in results if not passed]
    print(f"{len(results)}件中 {len(results) - len(failed)}件合格")
    (OUT / "結果.json").write_text(json.dumps(results, ensure_ascii=False, indent=1), encoding="utf-8")
    sys.exit(1 if failed else 0)
