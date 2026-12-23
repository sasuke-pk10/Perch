#!/usr/bin/env python3
"""Kiro CLI V3 の代役。Hook の形式は公式資料どおりだが、画面は仮のもの。
入力欄に permit / trusted を送ると、承認を待つ場面と、自動で認められる場面になる。"""

import json
import os
import subprocess
import sys
import termios
import time
import tty

path = os.path.expanduser("~/.kiro/hooks/perch.json")
config = json.load(open(path)) if os.path.exists(path) else {"version": "v1", "hooks": []}
assert config["version"] == "v1"


def hook(trigger, **fields):
    data = json.dumps({"hook_event_name": trigger, "session_id": "a", **fields})
    for entry in config["hooks"]:
        if entry["trigger"] == trigger:
            assert entry["name"] and entry["action"]["type"] == "command"
            done = subprocess.run(entry["action"]["command"], shell=True, input=data.encode(), stdout=subprocess.PIPE)
            # 出力は会話に混ざりうるので、何も出してはいけない。
            assert done.returncode == 0 and done.stdout == b"", done


def show(*lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(lines))
    sys.stdout.flush()


def wait():
    text = ""
    while not text.endswith("\r"):
        text += os.read(0, 1024).decode()
    return text[:-1]


before = termios.tcgetattr(0)
tty.setraw(0)
try:
    hook("SessionStart")
    show("はじめまして")
    while True:
        prompt = wait()
        hook("UserPromptSubmit", prompt=prompt)
        tool = {"tool_name": "shell", "tool_input": {"command": "npm test"}}
        hook("PermissionRequest", **tool)
        if prompt == "permit":
            show("Allow shell?", "npm test", "> Yes")
            wait()
        else:
            time.sleep(0.2)
        hook("PostToolUse", **tool)
        show("終わりました: " + prompt)
        hook("Stop")
finally:
    termios.tcsetattr(0, termios.TCSANOW, before)
