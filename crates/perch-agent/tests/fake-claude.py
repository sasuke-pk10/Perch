#!/usr/bin/env python3
"""Claude Code 2.1.357 の画面・キー操作・Hook を写し取った代役。
実物にログインできない GitHub Actions で、検知から返答までを確かめるために使う。
入力欄に ask / pair / multi / bash / edit / twin / plan / error のどれかを送ると、その場面になる。
起動の引数に scene:<名前> を渡すと、~/scenes.json に書いた場面から始まる（Store の画像用）。"""

import json
import os
import subprocess
import sys
import termios
import tty

settings = json.loads(sys.argv[sys.argv.index("--settings") + 1]) if "--settings" in sys.argv else {}
pending = b""


def hook(event, **fields):
    data = json.dumps({"hook_event_name": event, "session_id": "fake", "cwd": os.getcwd(), **fields})
    for group in settings.get("hooks", {}).get(event, []):
        for entry in group["hooks"]:
            subprocess.run(entry["command"], shell=True, input=data.encode(), stdout=subprocess.DEVNULL)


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
        return ("paste", body.decode())
    for size in (3, 1):
        if size == 1 or pending[:2] == b"\x1b[":
            taken, pending = pending[:size], pending[size:]
            break
    while taken[0] >= 0x80:
        try:
            return ("char", taken.decode())
        except UnicodeDecodeError:
            if not pending:
                pending = os.read(0, 65536)
            taken, pending = taken + pending[:1], pending[1:]
    return ("key", taken.decode())


def draw(lines):
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(["❯ 前の発言", *lines]))
    sys.stdout.flush()


def edit(text, value):
    if value[0] == "paste" or (value[0] == "char" or value[1].isprintable()):
        return text + value[1]
    return text[:-1] if value[1] == "\x7f" else text


def dialog(questions):
    """回答を返す。Esc で取りやめたら None。"""
    answers = [None] * len(questions)
    checked = [set() for _ in questions]
    typed = [""] * len(questions)
    at, cursor = 0, 0
    while True:
        if at == len(questions):
            draw(["  Ask  Submit", "  ❯ 1. Submit answers", "    2. Cancel", "  enter to select · esc to cancel"])
            kind, value = key()
            if value == "1":
                return answers
            if value in ("2", "\x1b"):
                return None
            continue
        question = questions[at]
        multi, own = question["multiSelect"], len(question["options"])
        lines = [f"  Ask · {question['header']}", f"  {question['question']}"]
        for index in range(own + 1):
            label = question["options"][index]["label"] if index < own else typed[at] or "Type something else"
            box = f"[{'✔' if index in checked[at] else ' '}] " if multi else ""
            head, *rest = label.split("\n")
            lines += [f"  {'❯' if cursor == index else ' '} {index + 1}. {box}{head}", *("       " + line for line in rest)]
            if index < own:
                lines.append("       " + question["options"][index]["description"])
        if multi:
            lines.append(f"  {'❯' if cursor == own + 1 else ' '}    {'Submit' if len(questions) == 1 else 'Next'}")
        draw([*lines, "  ↑/↓ to navigate · esc to cancel"])
        kind, value = key()

        def finish(answer):
            answers[at] = answer
            return at + 1

        if kind == "paste" or (cursor == own and kind == "key" and value.isprintable()):
            typed[at], cursor = typed[at] + value, own
        elif value == "\x1b":
            return None
        elif value == "\x1b[A":
            cursor = max(0, cursor - 1)
        elif value == "\x1b[B":
            cursor = min(own + multi, cursor + 1)
        elif value == "\x1b[C":
            if len(questions) > 1 and cursor <= own:
                answers[at] = [question["options"][i]["label"] for i in sorted(checked[at]) if i < own]
                at, cursor = at + 1, 0
            elif multi:
                cursor = own + 1
        elif value.isdigit() and 1 <= int(value) <= own + 1:
            index = int(value) - 1
            if multi:
                checked[at] ^= {index}
            elif index == own:
                cursor = own
            else:
                at, cursor = finish([question["options"][index]["label"]]), 0
        elif value == "\r":
            if multi and cursor == own:
                cursor = own + 1
            elif multi and cursor == own + 1:
                labels = [question["options"][i]["label"] for i in sorted(checked[at]) if i < own]
                at, cursor = finish(labels + [typed[at]] * (own in checked[at])), 0
            elif not multi:
                label = typed[at] if cursor == own else question["options"][cursor]["label"]
                at, cursor = finish([label]), 0
        if len(questions) == 1 and at == 1:
            return answers


def menu(head, labels, amend=None):
    """選んだ番号と、添えた文を返す。Esc なら None。"""
    cursor, typed, amending = 0, "", False
    while True:
        lines = list(head)
        for index, label in enumerate(labels):
            if index == len(labels) - 1:
                label = f"No, {typed}" if amend and typed else "No, and tell Claude what to do differently" if amending else typed or label
            lines.append(f" {'❯' if cursor == index else ' '} {index + 1}. " + label.replace("\n", "\r\n      "))
        draw([*lines, " esc to cancel"])
        kind, value = key()
        last = cursor == len(labels) - 1
        if kind == "paste":
            typed += value
        elif value == "\x1b":
            return None, ""
        elif value == "\x1b[A":
            cursor = max(0, cursor - 1)
        elif value == "\x1b[B":
            cursor = min(len(labels) - 1, cursor + 1)
        elif value == "\t" and amend and last:
            amending = True
        elif value == "\r":
            return cursor, typed
        elif value.isdigit() and 1 <= int(value) <= len(labels):
            if amend or int(value) < len(labels):
                return int(value) - 1, ""
            cursor = len(labels) - 1


def option(label):
    return {"label": label, "description": f"{label}にします"}


def question(header, text, labels, multi=False):
    return {"question": text, "header": header, "multiSelect": multi, "options": [option(label) for label in labels]}


def stop(message):
    hook("Stop", last_assistant_message=message, background_tasks=[])
    return message


def turn(prompt, scene={}):
    hook("UserPromptSubmit", prompt=prompt)
    if "done" in scene:
        return stop(scene["done"])
    if prompt in ("ask", "pair", "multi"):
        questions = scene.get("ask") or {
            "ask": [question("果物", "好きな果物は？", ["りんご", "ぶどう"])],
            "pair": [question("反映先", "反映先は？", ["開発", "検証", "本番"], True), question("移行", "移行方法は？", ["変換", "一括"])],
            "multi": [question("反映先", "反映先は？", ["開発", "検証", "本番"], True)],
        }[prompt]
        tool = {"tool_name": "AskUserQuestion", "tool_input": {"questions": questions}}
        hook("PermissionRequest", **tool)
        answers = dialog(questions)
        if answers is None:
            return "中断"
        tool["tool_input"] = {"questions": questions, "answers": {q["question"]: ", ".join(a) for q, a in zip(questions, answers)}}
        hook("PostToolUse", **tool)
        return stop("回答: " + " / ".join(", ".join(answer) for answer in answers))
    if prompt == "bash":
        command = "touch /tmp/perch-example"
        tool = {"tool_name": "Bash", "tool_input": {"command": command, "description": "ファイルを作る"}}
        hook("PermissionRequest", **tool)
        head = [" Bash command", " " + command, " Do you want to proceed?"]
        choice, why = menu(head, ["Yes", "Yes, and always allow access to /tmp", "No"], amend=True)
        if choice is None or (choice == 2 and not why):
            return "中断"
        if choice == 2:
            return stop("拒否: " + why)
        hook("PostToolUse", **tool)
        return stop(["今回だけ許可", "ずっと許可"][choice])
    if prompt == "edit":
        tool = {"tool_name": "Edit", "tool_input": {"file_path": "/work/shop/src/a.txt", "old_string": "古い", "new_string": "新しい"}}
        hook("PermissionRequest", **tool)
        head = [" Edit file", " src/a.txt", " - 古い", " + 新しい", " Do you want to make this edit to a.txt?"]
        choice, _ = menu(head, ["Yes", "Yes, allow all edits during this session", "No"], amend=True)
        hook("PostToolUse", **tool)
        return stop("編集を許可" if choice == 0 else "編集を拒否")
    if prompt == "twin":
        # 手伝いの2つが同時に許可を求め、画面には1つずつ出る。
        tools = [{"tool_name": "Bash", "tool_input": {"command": "cd /home/me/work/my-project && " + rest}} for rest in ("npm test", "rm -rf build")]
        for tool in tools:
            hook("PermissionRequest", **tool)
        for tool in tools:
            choice, _ = menu([" Bash command", " " + tool["tool_input"]["command"], " Do you want to proceed?"], ["Yes", "No"], amend=True)
            if choice == 0:
                hook("PostToolUse", **tool)
        return stop("終わり")
    if prompt == "plan":
        plan = scene.get("plan", "# 手順\n\n1. 直す\n2. 確かめる")
        hook("PermissionRequest", tool_name="ExitPlanMode", tool_input={"plan": plan})
        head = ["   Here is Claude's plan:", "   1. 直す", "   2. 確かめる", "   Would you like to proceed?"]
        choice, why = menu(head, ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"])
        if choice is None:
            return "中断"
        return stop(["自動で進める", "手動で確認しながら進める", "差し戻し: " + why][choice])
    if prompt == "error":
        hook("StopFailure", error="rate_limit", last_assistant_message="API Error: Rate limit reached")
        return "API Error"
    return stop("受け取り: " + prompt)


def main():
    before = termios.tcgetattr(0)
    tty.setraw(0)
    sys.stdout.write("\x1b[?2004h")
    try:
        hook("SessionStart", source="startup")
        said, text = "はじめまして", ""
        if sys.argv[-1].startswith("scene:"):
            with open(os.path.expanduser("~/scenes.json"), encoding="utf-8") as scenes:
                scene = json.load(scenes)[sys.argv[-1][6:]]
            said = turn(next(iter(scene)), scene)
        while True:
            draw([f"⏺ {said}", "─" * 40, "❯ " + text.replace("\n", "\r\n  "), "─" * 40, "  ? for shortcuts"])
            value = key()
            if value[1] == "\r" and text:
                said, text = turn(text), ""
            elif value[1] in ("\x03", "\x04"):
                return
            else:
                text = edit(text, value)
    finally:
        sys.stdout.write("\x1b[?2004l\r\n")
        sys.stdout.flush()
        termios.tcsetattr(0, termios.TCSANOW, before)


main()
