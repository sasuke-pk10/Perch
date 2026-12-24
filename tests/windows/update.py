"""パッケージとして動いている Perch で、更新の確認を最後まで動かし、結果の言葉を出す。

Store から入れたものではないので、新しい版は見つからない。固まらず、答えが返ることだけを確かめる。
"""

import sys
import time

from playwright.sync_api import sync_playwright

sys.stdout.reconfigure(encoding="utf-8")
with sync_playwright() as playwright:
    for _ in range(60):
        try:
            browser = playwright.chromium.connect_over_cdp("http://127.0.0.1:9222")
            page = next(page for page in browser.contexts[0].pages if "settings.html" in page.url)
            break
        except Exception:
            time.sleep(0.5)
    page.get_by_role("button", name="更新を確認").click()
    page.wait_for_function("/最新の版です|確かめられませんでした/.test(document.querySelector('#update').innerText)", timeout=60000)
    print("合格 更新の確認が返る:", page.locator("#update [role=status]").inner_text())
