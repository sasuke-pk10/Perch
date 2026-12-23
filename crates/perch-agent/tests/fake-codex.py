#!/usr/bin/env python3
"""Codex 0.180.0 の承認画面と待たない質問（実物を採取）、待つ質問の画面（公開ソース）を写し取った代役。
入力欄に bash / auto / odd / ask / left のどれかを送ると、その場面になる。
FAKE_TRUST=1 の時だけ、利用者が Hook を認めた後として `-c` の Hook を動かす。"""

import json
import os
import re
import subprocess
import sys
import termios
import time
import tty

if "--version" in sys.argv:
    print("codex-cli " + os.environ.get("FAKE_VERSION", "0.180.0"))
    sys.exit(0)

hooks = {}
for name, value in zip(sys.argv, sys.argv[1:]):
    found = re.match(r'hooks\.(\w+)=.*command=("(?:[^"\\]|\\.)*")', value)
    if name == "-c" and found and os.environ.get("FAKE_TRUST"):
        hooks[found[1]] = json.loads(found[2])
pending = b""


def hook(event, **fields):
    if event in hooks:
        data = json.dumps({"hook_event_name": event, "session_id": "fake", **fields})
        subprocess.run(hooks[event], shell=True, input=data.encode(), stdout=subprocess.DEVNULL)


def key():
    global pending
    if not pending:
        pending = os.read(0, 65536)
        if not pending:
            sys.exit(0)
    if pending.startswith(b"\x1b[200~"):
        while b"\x1b[201~" not in pending:
            pending += os.read(0, 65536)
        body, pending = pending[6:].split(b"\x1b[201~", 1)
        return "paste", body.decode()
    size = 3 if pending[:2] == b"\x1b[" else 1
    taken, pending = pending[:size], pending[size:]
    return "key", taken.decode()


def draw(lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(["› 前の発言", *lines]))
    sys.stdout.flush()


def move(value, cursor, count):
    return (cursor + {"\x1b[A": -1, "\x1b[B": 1}.get(value, 0)) % count


def approve(command, reason):
    labels = ["Yes, proceed (y)", "Yes, and don't ask again for this command in this session (a)", "No, and tell Codex what to do differently (esc)"]
    cursor = 0
    while True:
        # 実物と同じく、長いコマンドは途中までしか出さない。
        draw(["", "  Would you like to run the following command?", "", f"  Reason: {reason}", "", f"  $ {command[:60]}", "",
              *(f"{'›' if cursor == i else ' '} {i + 1}. {label}" for i, label in enumerate(labels)), "", "  Press enter to confirm or esc to cancel"])
        _, value = key()
        cursor = move(value, cursor, 3)
        if value in "123":
            return int(value) - 1
        if value == "\r":
            return cursor
        if value == "\x1b":
            return 2


def ask():
    options = [("案A", "速い"), ("案B", "確実"), ("None of the above", "Optionally, add details in notes (tab)")]
    cursor, notes = 0, None
    while True:
        lines = ["  Question 1/1 (1 unanswered)", "  どれにしますか？", ""]
        lines += [f"  {'›' if cursor == i else ' '} {i + 1}. {name:<18} {text}" for i, (name, text) in enumerate(options)]
        if notes is None:
            draw([*lines, "", "  tab to add notes | enter to submit answer | esc to interrupt"])
        else:
            draw([*lines, "", "  › " + (notes or "Add notes"), "", "  tab or esc to clear notes | enter to submit answer"])
        kind, value = key()
        if notes is not None and (kind == "paste" or value.isprintable()):
            notes += value
        elif value == "\r":
            return options[cursor][0] + (f"（{notes}）" if notes else "")
        elif value == "\t":
            notes = "" if notes is None else None
        elif value.isdigit() and 1 <= int(value) <= 3:
            return options[int(value) - 1][0]
        else:
            cursor = move(value, cursor, 3)


def stop(message):
    hook("Stop", last_assistant_message=message)
    return message


def turn(prompt):
    hook("UserPromptSubmit", prompt=prompt)
    if prompt in ("bash", "auto"):
        command = "touch " + "/tmp/perch-example" * 5
        tool = {"tool_name": "Bash", "tool_input": {"command": command, "description": "ファイルを作る"}}
        hook("PermissionRequest", **tool)
        if prompt == "auto":
            draw(["• Reviewing approval request (1s • esc to interrupt)", "  └ " + command[:60]])
            time.sleep(1.5)
        else:
            choice = approve(command, "ファイルを作るため")
            if choice == 2:
                return "Conversation interrupted"
            if choice == 1:
                return stop("ずっと許可")
        hook("PostToolUse", **tool)
        return stop("今回だけ許可")
    if prompt == "odd":
        # 将来の版で文言が変わった場合。
        hook("PermissionRequest", tool_name="Bash", tool_input={"command": "ls"})
        draw(["  Allow Codex to run this?", "", "  $ ls", "", "› 1. Allow", "  2. Deny"])
        key()
        return stop("進んだ")
    if prompt == "left":
        questions = [{"title": "色は？", "options": ["青", "緑"]}, {"title": "大きさは？", "options": ["大", "小"]}]
        hook("PostToolUse", tool_name="request_user_input_async", tool_input={"questions": questions}, tool_response='{"accepted":true}')
        return stop("了解")
    if prompt == "ask":
        return stop("回答: " + ask())
    return stop("受け取り: " + prompt)


def main():
    before = termios.tcgetattr(0)
    tty.setraw(0)
    sys.stdout.write("\x1b[?2004h")
    try:
        hook("SessionStart", source="startup")
        said, text = "はじめまして", ""
        while True:
            draw([f"• {said}", "", "› " + (text or "Ask Codex to do anything"), "", "  ? for shortcuts"])
            kind, value = key()
            if kind == "key" and value == "\r" and text:
                said, text = turn(text), ""
            elif value in ("\x03", "\x04"):
                return
            elif kind == "paste" or value.isprintable():
                text += value
    finally:
        sys.stdout.write("\x1b[?2004l\r\n")
        sys.stdout.flush()
        termios.tcsetattr(0, termios.TCSANOW, before)


main()
