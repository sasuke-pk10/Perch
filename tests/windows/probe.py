import ctypes, os, subprocess, time, urllib.request
from pathlib import Path
from PIL import ImageGrab

out = Path("probe"); out.mkdir(exist_ok=True)
exe = str(Path("perch/Perch.exe").resolve())
print("管理者:", ctypes.windll.shell32.IsUserAnAdmin(), "exe:", os.path.exists(exe), os.listdir("perch"))
env = {**os.environ, "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": "--remote-debugging-port=9222"}


def ps(command):
    return subprocess.run(["powershell", "-NoProfile", "-Command", command], capture_output=True, encoding="utf-8", errors="replace").stdout.strip()


def look(name, start):
    print(f"\n==== {name}", flush=True)
    process = start()
    answer = None
    for _ in range(24):
        time.sleep(0.5)
        try:
            answer = urllib.request.urlopen("http://127.0.0.1:9222/json", timeout=1).read()[:300]
            break
        except Exception as error:
            answer = error
    print("終了コード:", process.poll(), "接続:", answer)
    print(ps("Get-CimInstance Win32_Process | ? { $_.Name -match 'Perch|msedgewebview2' } | % { $_.Name + ' ' + $_.ProcessId + ' ' + ($_.CommandLine -replace '--(?!remote|user-data|type|webview-exe-name)\\S+','') }")[:2500])
    print(ps("Get-Process Perch -ErrorAction SilentlyContinue | % { $_.MainWindowTitle + ' / ' + $_.Responding }"))
    ImageGrab.grab().save(out / f"{name}.png")
    subprocess.run(["taskkill", "/F", "/T", "/IM", "Perch.exe"], capture_output=True)
    time.sleep(2)


look("1-そのまま", lambda: subprocess.Popen([exe], env=env))
look("2-一般権限", lambda: subprocess.Popen(["runas", "/trustlevel:0x20000", exe], env=env))
key = r"HKLM\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
subprocess.run(["reg", "add", key, "/v", "Perch.exe", "/t", "REG_SZ", "/d", "--remote-debugging-port=9222", "/f"])
look("3-ポリシー", lambda: subprocess.Popen([exe], env=env))
print(ps("Get-WinEvent -FilterHashtable @{LogName='Application'; StartTime=(Get-Date).AddMinutes(-5)} -ErrorAction SilentlyContinue | ? { $_.Message -match 'Perch|webview' } | select -First 5 | % Message"))
