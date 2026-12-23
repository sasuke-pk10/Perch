#!/usr/bin/env python3
"""Kiro CLI 3.14.0 の Hook と画面を、実物から写し取った代役。音は鳴らさない。
入力欄に permit / write / ask / trusted / queue / gap / edits / helper を送ると、その場面になる。"""

import json
import os
import re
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
        if entry["trigger"] == trigger and re.search(entry.get("matcher", ""), fields.get("tool_name", "")):
            assert entry["name"] and entry["action"]["type"] == "command"
            done = subprocess.run(entry["action"]["command"], shell=True, input=data.encode(), stdout=subprocess.PIPE)
            # 出力は会話に混ざりうるので、何も出してはいけない。
            assert done.returncode == 0 and done.stdout == b"", done


def show(*lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(lines))
    sys.stdout.flush()


def key():
    data = os.read(0, 1024).decode()
    if data.startswith("\x1b[200~"):
        while not data.endswith("\x1b[201~"):
            data += os.read(0, 1024).decode()
        return data[6:-6]
    return data


def move(value, at, count):
    return (at + {"\x1b[A": -1, "\x1b[B": 1, "\x1bOA": -1, "\x1bOB": 1}.get(value, 0)) % count


def marked(names, at):
    return [(" ❯ " if at == i else "   ") + name for i, name in enumerate(names)]


def approve(title, about, above, below=()):
    """番号キーは効かない。断っても止まらず、作業を続ける。"""
    names = ["Allow once", "Deny once", "Create allow rule to approve future similar actions", "Create deny rule to block future similar actions"]
    at = 0
    while True:
        show("  1. 前の会話の箇条書き", "  2. その続き", *above, "", "─" * 60, *[f" {row}" for row in f"{title} requires approval".split("\n")], f" {about}", "", *marked(names, at), *below, "─" * 60, " esc to close · ↑↓ to navigate · ↵ to select · Tab to edit")
        value = key()
        if value == "\r":
            return ["今回だけ許可", "拒否", "ずっと許可", "ずっと拒否"][at]
        if value == "\x1b":
            return "取り消し"
        at = move(value, at, len(names))


def ask(question, options):
    at, text = 0, ""
    while True:
        names = [f"{i + 1}. {one['title']}{' (recommended)' if one.get('recommended') else ''}\r\n      {one['description']}\r\n" for i, one in enumerate(options)]
        show("─" * 60, " Question", f" {question.replace('**', '')}", "", *marked([*names, text or "Type a different answer…"], at), "─" * 60, "   esc to cancel · ↑↓ to navigate · ↵ to submit")
        value = key()
        if value == "\r" and (at < len(options) or text):
            return options[at]["title"] if at < len(options) else text
        if value.startswith("\x1b"):
            at = move(value, at, len(options) + 1)
        elif at == len(options) and value.isprintable():
            text += value


def compose(said):
    text = ""
    while True:
        show(f"  {said}", "Default · qwen3-coder-next", f"›  {text or 'ask a question or describe a task ↵'}")
        value = key()
        if value == "\r" and text:
            return text
        text += value.removesuffix("\r")
        if value.endswith("\r") and text:
            return text


before = termios.tcgetattr(0)
tty.setraw(0)
sys.stdout.write("\x1b[?2004h")
try:
    said, started = "はじめまして", False
    while True:
        prompt = compose(said)
        hook("UserPromptSubmit", prompt=prompt)
        if not started:
            hook("SessionStart")
            started = True
        said = prompt
        if prompt in ("permit", "trusted"):
            command = "npm run deploy -- --target production --region ap-northeast-1"
            tool = {"tool_name": "execute_bash", "tool_input": {"command": command, "description": "配る"}}
            hook("PermissionRequest", **tool, permission={"capability": "shell", "resource": command, "command": command})
            if prompt == "permit":
                said = approve("配る", f"shell → {command}", [f"↓ Shell {command}", "    └ waiting for your approval"])
            else:
                time.sleep(3)
            tool["tool_input"].update(cwd=None, timeout=None)
            hook("PostToolUse", **tool)
        elif prompt == "write":
            tool = {"tool_name": "fs_write", "tool_input": {"path": "/work/memo.txt", "text": "一行目\n二行目"}}
            hook("PermissionRequest", **tool, permission={"capability": "fs_write", "resource": "memo.txt"})
            said = approve("Write File", "fs_write → memo.txt", ["↓ Write /work/memo.txt", "    added 2 lines in memo.txt"], [" " + "─" * 58, "   Allow once and enable Approve for me"])
            hook("PostToolUse", **tool)
        elif prompt in ("queue", "gap"):
            # 実物でも、同時に頼まれた2件目の承認欄は、1件目に答えた直後に出る。
            approve("調べる", "shell → echo first", ["↓ Shell echo first"])
            if prompt == "gap":
                show("Thinking...")
                time.sleep(0.1)
            said = "2件目は" + approve("とても長い説明なので\n見出しが折り返す", "shell → rm -rf /work", ["↓ Shell rm -rf /work"])
        elif prompt == "edits":
            answers = []
            for text in ("古い差分", "新しい差分"):
                answers.append(approve("Write File", "fs_write → memo.txt", ["↓ Write /work/memo.txt", f"     1+  {text}"]))
            said = "と".join(answers)
        elif prompt == "helper":
            # 実物の並び。手伝いは別のセッションとして届き、メインは一度手を止めて待つ。
            hook("Stop", running_jobs=[{"job_id": "sess_helper", "kind": "subagent"}])
            tool = {"session_id": "sess_helper", "tool_name": "execute_bash", "tool_input": {"command": "python3 -c 1", "description": "計算する"}}
            hook("PermissionRequest", **tool, permission={"capability": "shell", "resource": "python3 -c 1", "command": "python3 -c 1"})
            show("• 了解", "─" * 60, " ⚠ 1 tool approval pending", "", " ❯ (a) Approve all pending", "   (f) Approve all pending and auto-approve future subagent requests", "   (c) Configure individually (agent monitor)", "   (x) Exit (cancel subagents)")
            while key() != "\r":
                pass
            show("• 了解", "─" * 60, "›  ask a question or describe a task ↵")
            hook("PostToolUse", **tool)
            hook("SubagentStop", session_id="sess_helper", last_assistant_message="42")
            time.sleep(0.5)
            hook("UserPromptSubmit", prompt="[JOB NOTIFICATION]")
        elif prompt == "ask":
            tool = {"tool_name": "user_input", "tool_input": {"question": "**どちらの色にしますか？**", "options": [{"title": "青", "description": "海の色", "recommended": True}, {"title": "緑", "description": "森の色"}]}}
            hook("PreToolUse", **tool)
            said = ask(**tool["tool_input"])
            hook("PostToolUse", **tool)
        said = "終わりました: " + said
        show(said)
        hook("Stop", running_jobs=[])
finally:
    sys.stdout.write("\x1b[?2004l")
    termios.tcsetattr(0, termios.TCSANOW, before)
