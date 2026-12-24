//! `perch hooks`。起動時の引数で Hook を渡せない CLI のために、利用者の設定ファイルへ登録する。
//! 勝手には書かない。何が変わるかを `show` で見せ、利用者が認めた時だけ `add` を呼ぶ。

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use perch_proto::Cli;
use serde_json::{Map, Value, json};

use crate::{setup, signal::hook_command};

/// Antigravity の設定の中で、Perch の分だけを見分ける名前。
const NAME: &str = "perch";

pub struct Change {
    pub path: PathBuf,
    pub before: Option<String>,
    /// None なら、ファイルごと取り除く。
    pub after: Option<String>,
}

pub fn adding(cli: Cli, home: &Path) -> io::Result<Change> {
    let command = |name: &str| {
        let program = home.join(setup::PLACE).join("perch");
        hook_command(&program.to_string_lossy(), name)
    };
    let path = path_of(cli, home)?;
    let before = read(&path)?;
    let after = match cli {
        Cli::Antigravity => {
            let mut hooks = parse(before.as_deref())?;
            let ours = antigravity(&command("antigravity"));
            if hooks.get(NAME) == Some(&ours) {
                before.clone()
            } else {
                hooks.insert(NAME.into(), ours);
                Some(pretty(&Value::Object(hooks)))
            }
        }
        _ => Some(pretty(&kiro(&command("kiro")))),
    };
    Ok(Change {
        path,
        before,
        after,
    })
}

pub fn removing(cli: Cli, home: &Path) -> io::Result<Change> {
    let path = path_of(cli, home)?;
    let before = read(&path)?;
    let after = match (cli, &before) {
        (Cli::Antigravity, Some(text)) => {
            let mut hooks = parse(Some(text))?;
            match hooks.shift_remove(NAME) {
                None => before.clone(),
                Some(_) if hooks.is_empty() => None,
                Some(_) => Some(pretty(&Value::Object(hooks))),
            }
        }
        _ => None,
    };
    Ok(Change {
        path,
        before,
        after,
    })
}

impl Change {
    pub fn is_needed(&self) -> bool {
        self.before != self.after
    }

    pub fn apply(&self) -> io::Result<()> {
        if !self.is_needed() {
            return Ok(());
        }
        // 見せた後に書き換えられていたら、その変更を消してしまう。
        if read(&self.path)? != self.before {
            return Err(io::Error::other(
                "設定ファイルが変わったので、やり直してください",
            ));
        }
        match &self.after {
            None => fs::remove_file(&self.path),
            Some(after) if self.before.is_some() => {
                setup::write_through(&self.path, after.as_bytes())
            }
            Some(after) => {
                if let Some(dir) = self.path.parent() {
                    fs::create_dir_all(dir)?;
                }
                fs::write(&self.path, after)
            }
        }
    }

    pub fn describe(&self, cli: Cli) -> Value {
        json!({ "cli": cli, "path": self.path, "before": self.before, "after": self.after })
    }
}

fn path_of(cli: Cli, home: &Path) -> io::Result<PathBuf> {
    match cli {
        Cli::Antigravity => Ok(home.join(".gemini/config/hooks.json")),
        Cli::Kiro => Ok(home.join(".kiro/hooks/perch.json")),
        Cli::Claude | Cli::Codex => Err(io::Error::other("この CLI には登録が要りません")),
    }
}

fn antigravity(command: &str) -> Value {
    let run = json!([{ "type": "command", "command": command, "timeout": 5 }]);
    let used = json!([{ "matcher": "ask_question|schedule", "hooks": run }]);
    json!({
        "SessionStart": run,
        "PreInvocation": run,
        "PreToolUse": used,
        "PostToolUse": used,
        "Stop": run,
    })
}

fn kiro(command: &str) -> Value {
    let hooks: Vec<Value> = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PermissionRequest",
        "PostToolUse",
        "Stop",
    ]
    .iter()
    .map(|trigger| {
        let mut hook = json!({
            "name": format!("Perch {trigger}"),
            "trigger": trigger,
            "action": { "type": "command", "command": command },
        });
        // 質問だけを知らせてもらう。
        if *trigger == "PreToolUse" {
            hook["matcher"] = json!("^user_input$");
        }
        hook
    })
    .collect();
    json!({ "version": "v1", "hooks": hooks })
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 読めない設定には手を出さない。
fn parse(text: Option<&str>) -> io::Result<Map<String, Value>> {
    match text.filter(|text| !text.trim().is_empty()) {
        None => Ok(Map::new()),
        Some(text) => serde_json::from_str(text)
            .map_err(|_| io::Error::other("いまの設定ファイルを読めないので、変更しません")),
    }
}

fn pretty(value: &Value) -> String {
    format!("{value:#}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("perch-register-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".gemini/config")).unwrap();
        home
    }

    #[test]
    fn 利用者の_hook_を残して足し_取り除くと元の中身に戻る() {
        let home = home("keep");
        let path = home.join(".gemini/config/hooks.json");
        let own = json!({ "z-lint": { "PostToolUse": [] }, "a-gate": { "enabled": false } });
        fs::write(&path, pretty(&own)).unwrap();
        adding(Cli::Antigravity, &home).unwrap().apply().unwrap();
        let added: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(added["a-gate"], own["a-gate"]);
        assert!(added[NAME]["Stop"].is_array());
        assert!(!adding(Cli::Antigravity, &home).unwrap().is_needed());
        removing(Cli::Antigravity, &home).unwrap().apply().unwrap();
        let removed: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(removed, own);
        assert_eq!(fs::read_to_string(&path).unwrap(), pretty(&own));
    }

    #[test]
    fn 自分で作ったファイルは残さず取り除く() {
        for cli in [Cli::Antigravity, Cli::Kiro] {
            let home = home(&format!("fresh-{cli:?}"));
            let change = adding(cli, &home).unwrap();
            change.apply().unwrap();
            assert!(change.path.exists());
            removing(cli, &home).unwrap().apply().unwrap();
            assert!(!change.path.exists());
        }
    }

    #[test]
    fn 読めない設定や_途中で変わった設定は書き換えない() {
        let home = home("broken");
        let path = home.join(".gemini/config/hooks.json");
        fs::write(&path, "{ // メモ\n}").unwrap();
        assert!(adding(Cli::Antigravity, &home).is_err());
        fs::write(&path, "{}").unwrap();
        let change = adding(Cli::Antigravity, &home).unwrap();
        fs::write(&path, "{\"new\":{}}").unwrap();
        assert!(change.apply().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"new\":{}}");
    }
}
