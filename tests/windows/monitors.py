"""本物の2画面で、帯が作業中のモニターへ移り、アプリのアイコンを隠さないことを確かめる。

2つ目のモニターは monitors.ps1 が用意する。引数は desktop.py と同じ。
"""

import json
import subprocess
import sys
import time
from ctypes import WINFUNCTYPE, Structure, byref, c_int, c_int64, c_uint8, c_uint32, create_unicode_buffer, sizeof, wintypes

import comtypes.client
import desktop
from desktop import (
    DISTRO, OUT, Perch, activate, area_of, away, check, click, front, move, press, results, shot, under,
    until, user32, window_titled, write, wsl,
)
from playwright.sync_api import sync_playwright

comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as uia  # noqa: E402

automation = comtypes.client.CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)

# アイコンがまとめられないよう、別々のアプリを開く。
APPS = ["msinfo32", "charmap", "regedit", "taskmgr", "mmc", "dxdiag", "perfmon", "resmon"]


def monitors():
    """メインを先頭にした、モニターの範囲。"""
    found = []

    @WINFUNCTYPE(wintypes.BOOL, wintypes.HMONITOR, wintypes.HDC, wintypes.LPRECT, wintypes.LPARAM)
    def look(_, __, rect, ___):
        area = rect.contents
        found.append((area.left, area.top, area.right, area.bottom))
        return True

    user32.EnumDisplayMonitors(None, None, look, 0)
    return sorted(found, key=lambda area: area[:2] != (0, 0))


def overlay():
    return user32.FindWindowW(None, "Perchlet")


def taskbar_on(monitor):
    window = user32.FindWindowW("Shell_TrayWnd", None)
    other = None
    while window:
        area = area_of(window)
        if monitor[0] <= area[0] < monitor[2] and monitor[1] <= area[1] < monitor[3]:
            return window
        window = other = user32.FindWindowExW(None, other, "Shell_SecondaryTrayWnd", None)
    raise AssertionError(f"{monitor} にタスクバーがない")


def buttons(monitor):
    """タスクバーに並ぶ（アプリのボタンの範囲, 時計や通知領域の左端）。"""
    everything = automation.ElementFromHandle(taskbar_on(monitor)).FindAll(uia.TreeScope_Descendants, automation.CreateTrueCondition())
    apps, tray = [], []
    for index in range(everything.Length):
        element = everything.GetElement(index)
        if element.CurrentControlType == uia.UIA_ButtonControlTypeId:
            area = element.CurrentBoundingRectangle
            (tray if element.CurrentClassName.startswith("SystemTray.") else apps).append((area.left, area.top, area.right, area.bottom))
    return apps, min(area[0] for area in tray)


def band(perch):
    """画面での帯の範囲。"""
    box = perch.overlay.locator(".band").bounding_box()
    ratio = perch.overlay.evaluate("devicePixelRatio")
    left, top, *_ = area_of(overlay())
    return left + box["x"] * ratio, top + box["y"] * ratio, left + (box["x"] + box["width"]) * ratio, top + (box["y"] + box["height"]) * ratio


def assert_clear(perch, monitor):
    """アイコンの絵に重ならず、時計の左にいる。ボタンの上下の余白には、縁にとまる鳥の足元が少しかかる。"""
    left, top, right, bottom = band(perch)
    apps, tray = buttons(monitor)
    ratio = perch.overlay.evaluate("devicePixelRatio")
    margin = 10 * ratio
    hidden = [area for area in apps if area[0] < right and left < area[2] and area[1] + margin < bottom and top < area[3] - margin]
    assert not hidden, f"帯 {(left, top, right, bottom)} がアイコン {hidden} に重なる"
    assert tray - 40 * ratio < right <= tray, f"帯の右端 {right} が時計の左端 {tray} の隣にない"


def network_icon(monitor):
    """通知領域にある、ネットワークのアイコンの中心。押すと、音量などのパネルが開く。"""
    kind = automation.CreatePropertyCondition(uia.UIA_ClassNamePropertyId, "SystemTray.AccentButton")
    area = automation.ElementFromHandle(taskbar_on(monitor)).FindFirst(uia.TreeScope_Descendants, kind).CurrentBoundingRectangle
    return (area.left + area.right) / 2, (area.top + area.bottom) / 2


def class_of(window):
    name = create_unicode_buffer(300)
    user32.GetClassNameW(window, name, 300)
    return name.value


def free(monitor):
    """アプリのボタンと、時計や通知領域の間の幅。"""
    apps, tray = buttons(monitor)
    return tray - max(area[2] for area in apps)


def seat(perch):
    return "縁" if perch.overlay.locator(".dock.edge").count() else "中"


def wait_on(perch, monitor, what, seconds=5):
    started = time.time()
    until(lambda: area_of(overlay()) == monitor and not perch.overlay.locator(".band.away").count(), what, seconds)
    took = time.time() - started
    time.sleep(0.8)
    desktop.assert_band_on_top(perch)
    return took


def rest(perch, seconds):
    """この間、帯がどこにいたか。"""
    places = set()
    for _ in range(int(seconds / 0.1)):
        places.add(area_of(overlay()))
        time.sleep(0.1)
    return places


# ---- モニターの倍率 ----


class Header(Structure):
    _pack_ = 4
    _fields_ = [("type", c_int), ("size", c_uint32), ("adapter", c_int64), ("id", c_uint32)]


class Scale(Structure):
    _pack_ = 4
    _fields_ = [("header", Header), ("least", c_int), ("now", c_int), ("most", c_int)]


class SetScale(Structure):
    _pack_ = 4
    _fields_ = [("header", Header), ("steps", c_int)]


class Name(Structure):
    _pack_ = 4
    _fields_ = [("header", Header), ("name", wintypes.WCHAR * 32)]


class Info(Structure):
    _fields_ = [("size", wintypes.DWORD), ("area", wintypes.RECT), ("work", wintypes.RECT), ("flags", wintypes.DWORD), ("name", wintypes.WCHAR * 32)]


def set_scale(monitor, steps):
    """設定アプリと同じ口で、勧められた倍率から何段か上げる。100% から2段で150%。"""
    info = Info(size=sizeof(Info))
    user32.GetMonitorInfoW(wintypes.HMONITOR(user32.MonitorFromRect(byref(wintypes.RECT(*monitor)), 2)), byref(info))
    paths, modes = c_uint32(), c_uint32()
    assert user32.GetDisplayConfigBufferSizes(2, byref(paths), byref(modes)) == 0
    path_data, mode_data = (c_uint8 * (72 * paths.value))(), (c_uint8 * (64 * modes.value))()
    assert user32.QueryDisplayConfig(2, byref(paths), path_data, byref(modes), mode_data, None) == 0
    for index in range(paths.value):
        start = index * 72
        adapter = int.from_bytes(bytes(path_data[start:start + 8]), "little", signed=True)
        source = int.from_bytes(bytes(path_data[start + 8:start + 12]), "little")
        name = Name(Header(1, sizeof(Name), adapter, source))
        assert user32.DisplayConfigGetDeviceInfo(byref(name)) == 0
        if name.name == info.name:
            now = Scale(Header(-3, sizeof(Scale), adapter, source))
            assert user32.DisplayConfigGetDeviceInfo(byref(now)) == 0
            change = SetScale(Header(-4, sizeof(SetScale), adapter, source), steps)
            assert user32.DisplayConfigSetDeviceInfo(byref(change)) == 0, f"倍率を変えられない（選べる段 {now.least}〜{now.most}）"
            time.sleep(3)
            return
    raise AssertionError(f"{info.name} が見つからない")


def main(perch):
    areas = monitors()
    print("モニター", areas, flush=True)
    assert len(areas) == 2, "2画面になっていない"
    first, second = areas

    def place(window, monitor):
        user32.ShowWindow(window, 9)
        user32.SetWindowPos(window, 0, monitor[0] + 60, monitor[1] + 40, 700, 420, 0x0010)

    def follow_screen(on):
        perch.overlay.evaluate("""async (on) => {
            const { invoke } = __TAURI_INTERNALS__;
            await invoke('save_settings', { next: { ...(await invoke('settings')), followScreen: on } });
        }""", on)

    def note(name):
        path = OUT.parent / f"{name}.txt"
        path.write_text("", encoding="utf-8")
        subprocess.Popen(["notepad.exe", str(path)])
        return until(lambda: window_titled(name), "メモ帳が開かない")

    source = subprocess.run(["wsl.exe", "-d", DISTRO, "--", "wslpath", "-u", str(desktop.FAKE.resolve()).replace("\\", "/")],
                            capture_output=True, encoding="utf-8").stdout.strip()
    perch.overlay.evaluate("(name) => __TAURI_INTERNALS__.invoke('install', { name })", DISTRO)
    wsl(f"mkdir -p ~/shop ~/bin && cp '{source}' ~/bin/claude && chmod +x ~/bin/claude && echo 'PATH=$HOME/bin:$PATH' >> ~/.bashrc")
    for title in ("Perchlet の設定", "Windows Subsystem for Linux"):
        if window_titled(title):
            user32.PostMessageW(window_titled(title), 0x0010, 0, 0)
    here = note("here")
    small = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=4)
    terminal_process = subprocess.Popen(
        ["conhost.exe", "wsl.exe", "-d", DISTRO, "--cd", "~/shop", "--exec", "bash", "-ic", r"printf '\033]0;shop\007'; claude; exec bash"],
        startupinfo=small)
    terminal = until(lambda: next((w for w in map(window_titled, ("shop", "conhost", "claude")) if w), None), "ターミナルが開かない")
    place(here, first)
    place(terminal, second)

    def work_on(window, monitor):
        activate(window)
        away()
        wait_on(perch, monitor, "作業する画面へ移らない")

    def back_to_terminal():
        """スタートやパネルが前にある間は、窓を前に出すよう頼んでも断られるので、題名の所を押す。"""
        left, top, *_ = area_of(terminal)
        click(left + 200, top + 12)
        until(lambda: front()[0] == terminal, "端末へ戻れない", 5)

    def ask():
        """端末は2つ目のモニターにあるので、作業する画面も移る。"""
        activate(terminal)
        write("ask")
        press(0x0D)

    @check("鳥はメインにいて、窓は1枚だけ")
    def _():
        activate(here)
        away()
        until(lambda: perch.overlay.locator(".band .seat").count() == 1, "鳥が現れない")
        wait_on(perch, first, "メインにいない")
        assert not user32.FindWindowExW(None, overlay(), None, "Perchlet"), "帯の窓が2枚ある"
        assert_clear(perch, first)
        shot("01-メイン")
        return seat(perch)

    @check("もう1つのモニターで窓を使うと、そこへ移る。作業中の窓からフォーカスを奪わない")
    def _():
        activate(terminal)
        for step in range(4):
            time.sleep(0.25)
            shot(f"02-移る途中-{step}")
        took = wait_on(perch, second, "移らない")
        assert front()[0] == terminal, front()
        assert_clear(perch, second)
        shot("03-移った後")
        return f"撮影のほかに {took:.1f}秒、{seat(perch)}"

    @check("少し触れただけの画面へは移らない")
    def _():
        work_on(terminal, second)
        for window in (here, terminal):
            press(0x87)
            user32.SetForegroundWindow(window)
            time.sleep(0.15)
            assert front()[0] == window, front()
        assert rest(perch, 2) == {second}, "通り過ぎただけで移った"

    @check("移った直後も、鳥のいない所のクリックを奪わない")
    def _():
        work_on(terminal, second)
        taken = {}
        # 戻る時は時計の上、行く時は、前の画面での位置と着いた位置の間。
        for window, monitor, spot in (here, first, (first[2] - 60, first[3] - 20)), (terminal, second, (second[0] + 1500, second[1] + 1000)):
            activate(window)
            until(lambda: area_of(overlay()) == monitor, "移らない", 5)
            taken[monitor] = 0
            for _ in range(30):
                taken[monitor] += under(*spot) == overlay()
                time.sleep(0.03)
        assert not any(taken.values()), f"クリックを奪った回数（30回中）: {taken}"

    @check("スタートを開いただけでは移らない")
    def _():
        work_on(terminal, second)
        press(0x5B)
        until(lambda: front()[0] != terminal, "スタートが開かない", 5)
        try:
            assert rest(perch, 2) == {second}, f"スタートで移った: {front()}"
        finally:
            back_to_terminal()

    @check("音量などのパネルを開いただけでは移らない")
    def _():
        work_on(terminal, second)
        click(*network_icon(first))
        try:
            until(lambda: class_of(front()[0]) == "ControlCenterWindow", "パネルが開かない", 5)
            panel = area_of(front()[0])
            assert panel[2] <= first[2], f"パネルが作業中の画面に開いた: {panel}"
            assert rest(perch, 2) == {second}, "パネルで移った"
            shot("04-音量などのパネル")
        finally:
            back_to_terminal()

    @check("作業中の画面で知らせ、そこで答えられる")
    def _():
        ask()
        until(lambda: "質問" in perch.overlay.locator(".band").inner_text(), "帯が伸びない")
        time.sleep(0.7)
        assert_clear(perch, second)
        shot("04-知らせ")
        move(second[0] + 900, second[1] + 300)
        move(*perch.spot(perch.overlay.locator(".band")))
        until(lambda: perch.overlay.locator(".list").count(), "一覧が開かない")
        time.sleep(0.5)
        shot("05-一覧")
        click(*perch.spot(perch.overlay.get_by_role("button", name="ぶどう")))
        until(lambda: perch.overlay.get_by_text("回答: ぶどう").count(), "返答が届かない")
        assert front()[0] == terminal, front()

    def draft(text):
        """質問を出し、端末のある画面で一覧を開いて書きかける。"""
        ask()
        until(lambda: perch.overlay.locator(".count.calling").count(), "質問が届かない")
        move(second[0] + 900, second[1] + 300)
        time.sleep(0.6)
        move(*perch.spot(perch.overlay.locator(".band")))
        until(lambda: perch.overlay.locator(".list").count(), "一覧が開かない")
        time.sleep(0.4)
        click(*perch.spot(perch.overlay.locator(".list textarea")))
        write(text)
        until(lambda: perch.overlay.locator(".list textarea").first.input_value() == text, "文字が入らない", 3)

    @check("書きかけて別の画面で作業を始めると、一覧を閉じてついてくる。書きかけは残る")
    def _():
        draft("みかんが")
        activate(here)
        assert rest(perch, 1.5) == {second}, "カーソルが一覧の上にあるのに移った"
        away()
        wait_on(perch, first, "ついてこない")
        assert front()[0] == here, f"作業中の窓からフォーカスを奪った: {front()}"
        assert not perch.overlay.locator(".list").count(), "一覧が開いたまま"
        perch.open_list()
        assert perch.overlay.locator(".list textarea").first.input_value() == "みかんが", "書きかけが消えた"
        shot("06-書きかけと一緒に移った")
        click(*perch.spot(perch.overlay.locator(".list textarea")))
        press(0x1B)
        until(lambda: not perch.overlay.locator(".list").count(), "Esc で一覧が閉じない")
        until(lambda: front()[0] == here, "Esc で閉じても、作業中の窓へ戻らない", 3)
        perch.open_list()
        assert perch.overlay.locator(".list textarea").first.input_value() == "みかんが", "Esc で書きかけが消えた"
        click(*perch.spot(perch.overlay.locator(".list textarea")))
        press(0x23)
        write("いい")
        press(0x0D)
        until(lambda: perch.overlay.get_by_text("回答: みかんがいい").count(), "返答が届かない")
        until(lambda: front()[0] == here, "作業中の窓へ戻らない", 3)
        away()

    @check("計画を開いて読んでいる間は、別の画面で作業しても残る")
    def _():
        work_on(terminal, second)
        write("plan")
        press(0x0D)
        until(lambda: perch.overlay.locator(".count.calling").count(), "計画が届かない")
        move(second[0] + 900, second[1] + 300)
        time.sleep(0.6)
        move(*perch.spot(perch.overlay.locator(".band")))
        until(lambda: perch.overlay.locator(".list").count(), "一覧が開かない")
        time.sleep(0.5)
        click(*perch.spot(perch.overlay.get_by_role("button", name="全文を開く")))
        until(lambda: perch.overlay.locator(".peek").count(), "計画が開かない")
        activate(here)
        away()
        assert rest(perch, 2) == {second}, "読んでいる途中で移った"
        assert perch.overlay.locator(".peek").count(), "計画が閉じた"
        shot("07-計画を読みながら")
        click(*perch.spot(perch.overlay.locator(".peek .body")))
        press(0x1B)
        until(lambda: not perch.overlay.locator(".peek").count(), "計画が閉じない")
        activate(here)
        away()
        wait_on(perch, first, "閉じても移らない")
        activate(terminal)
        press(0x1B)
        activate(here)

    @check("作業中の画面が全画面になると、空いている画面へ移る")
    def _():
        style = user32.GetWindowLongPtrW(here, -16)
        activate(terminal)
        place(here, second)
        wait_on(perch, second, "移らない")
        try:
            activate(here)
            user32.SetWindowLongPtrW(here, -16, style & ~0x00C40000)
            user32.SetWindowPos(here, 0, second[0], second[1], second[2] - second[0], second[3] - second[1], 0x0020)
            until(lambda: perch.overlay.locator(".slot.hidden").count() or area_of(overlay()) == first, "全画面の上に残る", 2)
            wait_on(perch, first, "空いている画面へ移らない")
            shot("08-全画面を避ける")
        finally:
            user32.SetWindowLongPtrW(here, -16, style)
            place(here, first)
        activate(here)

    opened = iter(APPS)

    def crowd(room):
        """アプリのボタンと時計の間が、この幅より狭くなるまでアプリを開く。"""
        for name in opened:
            subprocess.Popen(["cmd", "/c", "start", "", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(1.5)
            if free(first) < room:
                break
        time.sleep(2.5)
        for window in (terminal, here):
            place(window, first)
        activate(here)
        away()
        wait_on(perch, first, "メインにいない")

    def ask_here():
        activate(terminal)
        write("ask")
        press(0x0D)
        activate(here)
        until(lambda: "質問" in perch.overlay.locator(".live[role=status]").text_content(), "知らせない")
        time.sleep(0.7)

    def answer():
        perch.open_list()
        click(*perch.spot(perch.overlay.get_by_role("button", name="ぶどう")))
        until(lambda: perch.overlay.get_by_text("回答: ぶどう").count(), "返答が届かない")
        away()

    @check("知らせる間だけ入らない時は、縁へ上がって知らせ、終わると中へ戻る")
    def _():
        perch.tidy()
        crowd(150)
        room = free(first)
        until(lambda: seat(perch) == "中", f"幅 {room} が空いているのに縁にいる", 5)
        assert_clear(perch, first)
        ask_here()
        assert seat(perch) == "縁", f"幅 {room} では伸びきらないのに、中にいる"
        assert_clear(perch, first)
        shot("09-縁へ上がって知らせる")
        until(lambda: seat(perch) == "中", "知らせが終わっても戻らない", 6)
        time.sleep(0.8)
        assert_clear(perch, first)
        answer()
        return f"空き {room}"

    @check("アイコンが並びきっても隠さない。縁でも引っ込められ、アプリを閉じると中へ戻る")
    def _():
        try:
            perch.tidy()
            crowd(0)
            room, before = free(first), seat(perch)
            assert_clear(perch, first)
            shot("10-並びきった")
            ask_here()
            assert_clear(perch, first)
            shot("10-並びきって知らせる")
            perch.open_list()
            shot("11-並びきった一覧")
            answer()
            # 一覧が開いている間は、居場所が変わらない。
            until(lambda: not perch.overlay.locator(".list").count(), "一覧が閉じない")
            time.sleep(0.8)
            assert seat(perch) == "縁", f"空き {room} に、件数の付いた帯が入っている"
            assert_clear(perch, first)

            # 縁では、鳥の中心がのぞく頭と重なるので、件数のあった所で確かめる。
            spot = perch.spot(perch.overlay.locator(".band .count"))
            perch.flick("11-縁で下へ引く")
            shot("11-縁で引っ込んだ")
            assert under(*spot) != overlay(), "引っ込んだのに、いた所のクリックを受ける"
            head = perch.spot(perch.overlay.locator(".peep"))
            assert under(*head) == overlay(), "のぞいている頭が押せない"
            click(*head)
            until(lambda: not perch.overlay.locator(".band.under").count(), "頭を押しても戻らない", 3)
            away()
            time.sleep(1)
            assert seat(perch) == "縁", "縁へ戻らない"
            desktop.assert_band_on_top(perch)
        finally:
            for name in APPS:
                subprocess.run(["taskkill", "/F", "/IM", f"{name}.exe"], capture_output=True)
        # 件数が付いたまま戻ることで、空きを測り直したと分かる。
        until(lambda: seat(perch) == "中", "アイコンが減っても戻らない")
        time.sleep(0.8)
        assert_clear(perch, first)
        perch.tidy()
        return f"空き {room}、ふだんは{before}"

    @check("倍率の違う画面へ移っても、大きさと位置が合う")
    def _():
        place(terminal, second)
        set_scale(second, 2)
        try:
            wide = next(area for area in monitors() if area[:2] != (0, 0))
            for step in range(2):
                activate(terminal)
                away()
                wait_on(perch, wide, "移らない")
                assert perch.overlay.evaluate("devicePixelRatio") == 1.5, "倍率が変わらない"
                assert_clear(perch, wide)
                shot(f"12-150%の画面-{step}")
                activate(here)
                wait_on(perch, first, "戻らない")
                assert perch.overlay.evaluate("devicePixelRatio") == 1, "倍率が戻らない"
                assert_clear(perch, first)
        finally:
            set_scale(second, 0)

    @check("設定をオフにすると、いつもメインにいる")
    def _():
        activate(terminal)
        wait_on(perch, second, "移らない")
        follow_screen(False)
        try:
            wait_on(perch, first, "メインへ戻らない")
            assert rest(perch, 1.5) == {first}, "オフなのに移った"
        finally:
            follow_screen(True)
        wait_on(perch, second, "オンに戻しても移らない")

    @check("空きを測り続けても、エクスプローラーに負担をかけない")
    def _():
        def spent(name):
            script = f"(Get-Process {name} | Measure-Object CPU -Sum).Sum"
            return float(subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, encoding="utf-8").stdout)

        def load(name, seconds=10):
            before, started = spent(name), time.time()
            time.sleep(seconds)
            return (spent(name) - before) / (time.time() - started)

        # 窓を動かした直後は続けて測るので、落ち着いてからの負荷を見る。
        time.sleep(5)
        measured, own = load("explorer"), load("Perch")
        perch.kill()
        alone = load("explorer")
        perch.start()
        until(lambda: perch.overlay.locator(".band .seat").count() == 1, "鳥が戻らない")
        assert measured - alone < 0.015, f"エクスプローラーの負荷が {alone:.1%} から {measured:.1%} に増えた"
        return f"1コアに対して、エクスプローラー {measured:.1%}（Perch がない時 {alone:.1%}）、Perch {own:.1%}"

    @check("モニターを外すと、メインへ戻る")
    def _():
        subprocess.run(["taskkill", "/F", "/IM", "IddSampleApp.exe"], capture_output=True)
        until(lambda: len(monitors()) == 1, "モニターが外れない")
        took = wait_on(perch, first, "メインへ戻らない", 10)
        # 画面の切り替えが落ち着いた後も、そのままいる。
        time.sleep(4)
        wait_on(perch, first, "落ち着いた後にいない")
        assert_clear(perch, first)
        shot("13-外した後")
        return f"{took:.1f}秒で"

    subprocess.run(["taskkill", "/F", "/T", "/PID", str(terminal_process.pid)], capture_output=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        perch = Perch(playwright)
        try:
            main(perch)
        except Exception:
            shot("途中で止まった")
            raise
        finally:
            perch.kill()
    failed = [name for passed, name in results if not passed]
    print(f"{len(results)}件中 {len(results) - len(failed)}件合格")
    (OUT / "結果.json").write_text(json.dumps(results, ensure_ascii=False, indent=1), encoding="utf-8")
    sys.exit(1 if failed else 0)
