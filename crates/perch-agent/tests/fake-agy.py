#!/usr/bin/env python3
"""Antigravity CLI の代役。
ask / asks / command は、1.6.3 の実物から写し取った Hook と画面。
permit / twice / numbers は、見覚えのない画面でも気づけることを確かめるための架空のもの。"""

import json
import os
import re
import subprocess
import sys
import termios
import time
import tty

path = os.path.expanduser("~/.gemini/config/hooks.json")
groups = json.load(open(path)).values() if os.path.exists(path) else []
turns = 0


def hook(event, **fields):
    data = json.dumps({"hookEventName": event, "conversationId": "a", "rootConversationId": "a", **fields})
    for group in groups:
        for entry in group.get(event, []):
            if not re.fullmatch(entry.get("matcher") or ".*", fields.get("toolCall", {}).get("name", "")):
                continue
            for run in entry.get("hooks", [entry]):
                done = subprocess.run(run["command"], shell=True, input=data.encode(), stdout=subprocess.PIPE)
                answer = json.loads(done.stdout)
                assert answer == ({"decision": "stop"} if event == "Stop" else {}), answer


def show(*lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(lines))
    sys.stdout.flush()


def key():
    """1回分の打鍵か、貼り付けた文章。"""
    data = os.read(0, 1024).decode()
    if data.startswith("\x1b[200~"):
        while not data.endswith("\x1b[201~"):
            data += os.read(0, 1024).decode()
        return "paste", data[6:-6]
    return "key", data


def menu(lines, at):
    return [("> " if at == i else "  ") + f"{i + 1}. {line}" for i, line in enumerate(lines)]


def question(number, count, asked):
    """1つの質問。番号で決まり、複数選択では印が付くだけ。"""
    many, own = asked["is_multi_select"], len(asked["options"])
    at, marks, writing, text = 0, set(), False, ""
    while True:
        names = [f"[{'x' if i in marks else ' '}] {name}" if many else name for i, name in enumerate(asked["options"])]
        lines = [f"? {one['question']}" for one in QUESTIONS] + ["Question", "─" * 40, f"Question {number}/{count}: {asked['question']}", ""]
        lines += menu(names + ["Write-in..."], at)
        lines += ["  Your answer:", f"  {text}", "  enter Submit · esc Back"] if writing else ["", "  ↑/↓ Navigate · enter Select · esc Skip"]
        show(*lines)
        kind, value = key()
        if writing:
            if kind == "paste":
                text += value
            elif value == "\r" and text:
                return ", ".join([asked["options"][i] for i in sorted(marks)] + [text])
            continue
        if value == "\x1b":
            return "User Skipped"
        if value.isdigit() and int(value) <= own + 1:
            at = int(value) - 1
            if at == own:
                writing = True
            elif many:
                marks ^= {at}
            else:
                return asked["options"][at]
        elif value == "\r":
            return ", ".join(asked["options"][i] for i in sorted(marks)) if many else asked["options"][at]


def ask(questions):
    global QUESTIONS
    QUESTIONS = questions
    call = {"id": f"call_{turns}", "name": "ask_question", "args": {"questions": questions}}
    hook("PreToolUse", stepIdx=2, toolCall=call)
    sys.stdout.write("\x07\x1b]9;Antigravity CLI needs tool confirmation\x07")
    answers = [f"A{i + 1}: {question(i + 1, len(questions), one)}" for i, one in enumerate(questions)]
    hook("PostToolUse", stepIdx=2, toolCall=call, result="\n".join(answers), error="")
    hook("PreInvocation", invocationNum=1)
    return " / ".join(answers)


def command():
    """コマンドの承認。断ると、何の Hook も出さずに入力欄へ戻る。"""
    run = "npm run deploy -- --target production --region ap-northeast-1"
    names = ["Yes, run command", f"Yes, and always allow in this conversation for commands that start with '{run}'", f"Yes, and always allow for commands that start with '{run}' (Persist to settings.json)", "No, cancel"]
    at = 0
    sys.stdout.write("\x07")
    while True:
        show("> 前の指示", f"● Ran ({run})", "Command", "Requesting permission for:", f"   {run}", "", "Run this command?", *menu(names, at), "", "  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command")
        _, value = key()
        if value in ("\x1b", "4"):
            return None
        if value in "123":
            return ["今回だけ許可", "会話の間ずっと許可", "設定に保存して許可"][int(value) - 1]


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
        turns += 1
        if prompt == "ask":
            prompt = ask([{"question": "どちらにしますか？", "options": ["甲", "乙"], "is_multi_select": False}])
        elif prompt == "asks":
            same = ["はい", "いいえ"]
            prompt = ask([
                {"question": "付け合わせは？", "options": ["豆", "芋", "米"], "is_multi_select": True},
                {"question": "包みますか？", "options": same, "is_multi_select": False},
                {"question": "急ぎますか？", "options": same, "is_multi_select": False},
            ])
        elif prompt == "command":
            prompt = command()
            if prompt is None:
                show("  ⎿  Interrupted · What should Antigravity CLI do instead?", "", "> Auto mode")
                continue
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
        elif prompt in ("helper", "slow", "server"):
            # 実物の並び。手を止めて裏のものを待つ時にも音を鳴らす。
            child = {"conversationId": "child"}
            if prompt != "server":
                hook("SessionStart", **child)
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
            row = "  ● Agent(self: Command Runner) · Gemini Neon  Processing... · 1s"
            show("  開始しました", "─" * 40, "> Auto mode", "─" * 40, row if prompt != "server" else "  ● [22:50:58] sleep 60 running")
            sys.stdout.write("\x07")
            sys.stdout.flush()
            if prompt == "server":
                continue
            # 音の後に画面を見る頃に、ちょうど承認の表示へ変わる。
            time.sleep(1.4)
            show(" ┃ self: Command Runner needs approval for Bash", " ┃ " + "─" * 30, " ┃", " ┃ rm -rf ./nothing-here", " ┃", " ┃ ctrl+k approve · alt+j manage", "─" * 40, "> Auto mode", "─" * 40, "  ● Agent(self: Command Runner) · Gemini Neon  Blocked")
            sys.stdout.write("\x07")
            sys.stdout.flush()
            while key()[1] != "\x0b":
                pass
            show("  開始しました", "─" * 40, "> Auto mode", "─" * 40, row)
            time.sleep(0.5)
            hook("PreInvocation", invocationNum=0)
            if prompt == "slow":
                # メインが最後の返事をした後に、手伝いが片付くことがある。
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
                show("  了解", "─" * 40, "> Auto mode", "─" * 40, row)
                sys.stdout.write("\x07")
                sys.stdout.flush()
                time.sleep(1)
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True, **child)
                continue
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True, **child)
        elif prompt in ("again", "leave"):
            child = {"conversationId": "child"}
            hook("SessionStart", **child)
            if prompt == "leave":
                # 手伝いが開発サーバーを裏に残して終わる。
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False, **child)
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
                show("  任せました", "─" * 40, "> Auto mode")
                continue
            # 一度終わった手伝いに、メインが追加で頼む。始まりの知らせは届かない。
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True, **child)
            time.sleep(0.3)
            hook("PreInvocation", invocationNum=0)
            hook("PreInvocation", invocationNum=0, **child)
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
            time.sleep(2.5)
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True, **child)
            hook("PreInvocation", invocationNum=0)
        elif prompt in ("timer", "nap"):
            # タイマーを仕掛けた会話は手を止め、鳴ると自分で続きを始める。1.6.4 の実物の並び。
            call = {"id": "call_timer", "name": "schedule", "args": {"DurationSeconds": 2, "Prompt": "続き"}}
            who = {"conversationId": "child"} if prompt == "nap" else {}
            if prompt == "nap":
                hook("SessionStart", **who)
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False)
            hook("PreToolUse", toolCall=call, **who)
            hook("PreInvocation", invocationNum=1, **who)
            hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=False, **who)
            show("  待ちます", "─" * 40, "> Auto mode")
            sys.stdout.write("\x07")
            sys.stdout.flush()
            time.sleep(2)
            hook("PostToolUse", toolCall=call, result="", error="", **who)
            hook("PreInvocation", invocationNum=0, **who)
            if prompt == "timer":
                prompt = ask([{"question": "次は？", "options": ["続ける", "やめる"], "is_multi_select": False}])
            else:
                time.sleep(1.5)
                hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True, **who)
                hook("PreInvocation", invocationNum=0)
        elif prompt == "title":
            sys.stdout.write("\x1b]0;busy\x07")
        show("終わりました: " + prompt, "", "> Auto mode")
        sys.stdout.write("\x07")
        sys.stdout.flush()
        hook("Stop", terminationReason="NO_TOOL_CALL", fullyIdle=True)
finally:
    sys.stdout.write("\x1b[?2004l\r\n")
    termios.tcsetattr(0, termios.TCSANOW, before)
