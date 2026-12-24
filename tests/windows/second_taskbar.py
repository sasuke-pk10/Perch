"""メイン以外のモニターのタスクバーの代役。CI の画面は1つなので、同じ名前の種類の窓を立てる。

画面の左下に、本物のタスクバーに重ねて置く。終了すると、モニターを外した時と同じように消える。
"""

import ctypes
from ctypes import wintypes

user32, kernel32 = ctypes.windll.user32, ctypes.windll.kernel32
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
PROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
user32.DefWindowProcW.argtypes, user32.DefWindowProcW.restype = PROC._argtypes_, PROC._restype_
kernel32.GetModuleHandleW.restype = wintypes.HMODULE


class WindowClass(ctypes.Structure):
    _fields_ = [("style", wintypes.UINT), ("proc", PROC), ("class_extra", ctypes.c_int), ("window_extra", ctypes.c_int),
                ("instance", wintypes.HINSTANCE), ("icon", wintypes.HICON), ("cursor", wintypes.HANDLE),
                ("background", wintypes.HBRUSH), ("menu", wintypes.LPCWSTR), ("name", wintypes.LPCWSTR)]


instance = kernel32.GetModuleHandleW(None)
kind = WindowClass(proc=PROC(user32.DefWindowProcW), instance=instance, background=6, name="Shell_SecondaryTrayWnd")
assert user32.RegisterClassW(ctypes.byref(kind)), ctypes.WinError()
user32.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD, *[ctypes.c_int] * 4,
                                   wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID]
user32.CreateWindowExW.restype = wintypes.HWND
height = user32.GetSystemMetrics(1)
# 最前面、タスクバーに出さない、フォーカスを取らない。
window = user32.CreateWindowExW(0x08000088, kind.name, None, 0x90000000, 0, height - 48, 620, 48, None, None, instance, None)
assert window, ctypes.WinError()
message = wintypes.MSG()
while user32.GetMessageW(ctypes.byref(message), None, 0, 0) > 0:
    user32.DispatchMessageW(ctypes.byref(message))
