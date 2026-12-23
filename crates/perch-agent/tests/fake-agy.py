#!/usr/bin/env python3
"""Antigravity CLI の代役。Hook の形式は公式資料どおりだが、画面は仮のもの。
実物の質問・承認画面は確かめていないので、Perch が画面の形に頼らないことの確認に使う。
入力欄に ask / permit / twice / numbers / title を送ると、その場面になる。"""

import json
import os
import subprocess
import sys
import termios
import tty

path = os.path.expanduser("~/.gemini/config/hooks.json")
groups = json.load(open(path)).values() if os.path.exists(path) else []
turns = 0


def hook(event, **fields):
    data = json.dumps({"hookEventName": event, "conversationId": "a", "rootConversationId": "a", **fields})
    for group in groups:
        for entry in group.get(event, []):
            for run in entry.get("hooks", [entry]):
                done = subprocess.run(run["command"], shell=True, input=data.encode(), stdout=subprocess.PIPE)
                answer = json.loads(done.stdout)
                assert answer == ({"decision": "stop"} if event == "Stop" else {}), answer


def show(*lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(lines))
    sys.stdout.flush()


def wait():
    text = ""
    while not text.endswith("\r"):
        text += os.read(0, 1024).decode().replace("\x1b[200~", "").replace("\x1b[201~", "")
    return text[:-1]


before = termios.tcgetattr(0)
tty.setraw(0)
sys.stdout.write("\x1b[?2004h")
try:
    hook("SessionStart")
    show("はじめまして")
    while True:
        prompt = wait()
        if prompt == "exit":
            break
        hook("PreInvocation", invocationNum=0)
        if prompt == "ask":
            call = {"name": "ask_question", "args": {"questions": [{"question": "どちらにしますか？", "options": ["甲", "乙"]}]}}
            hook("PreToolUse", toolCall=call)
            show("どちらにしますか？", "* 甲", "* 乙")
            wait()
            hook("PostToolUse", toolCall=call)
        elif prompt == "permit":
            show("Allow this command?", "* Yes")
            sys.stdout.write("\x07")
            sys.stdout.flush()
            wait()
        elif prompt in ("twice", "numbers"):
            for command in ("ls", "rm -rf /") if prompt == "twice" else ("rm -rf build-1", "rm -rf build-2"):
                at = 0
                while True:
                    show("Allow this command?", command, *(("* " if at == i else "  ") + name for i, name in enumerate(["Yes", "No"])))
                    if at == 0:
                        sys.stdout.write("\x07")
                        sys.stdout.flush()
                    pressed = os.read(0, 1024)
                    if pressed == b"\r":
                        break
                    at = 1 if pressed in (b"\x1b[B", b"\x1bOB") else at
        elif prompt == "title":
            sys.stdout.write("\x1b]0;busy\x07")
        show("終わりました: " + prompt)
        sys.stdout.write("\x07")
        sys.stdout.flush()
        hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True)
finally:
    sys.stdout.write("\x1b[?2004l\r\n")
    termios.tcsetattr(0, termios.TCSANOW, before)
