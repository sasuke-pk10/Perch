//! WSL 側の `perch` を起動・導入・更新・削除する。Mac では、同じことを手元のシェルで行う。

use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde::{Deserialize, Serialize};

use crate::link::{NOT_INSTALLED, OUTDATED, Sources};

const HOME: &str = r#"d="$HOME/.local/share/perch""#;

/// アプリに同梱した、WSL へ入れる `perch`。
#[derive(Clone)]
pub struct Wsl {
    x64: PathBuf,
    arm64: PathBuf,
    wake_dir: PathBuf,
    /// 入れ替えが要るかを見分ける印。
    build: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Distribution {
    pub name: String,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookChange {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

fn hooks(action: &str) -> String {
    format!(r#"{HOME}; exec "$d/perch" hooks {action} "$1""#)
}

impl Wsl {
    pub fn new(resources: &Path, wake_dir: PathBuf, build: &str) -> Self {
        Self {
            x64: resources.join("perch-x86_64"),
            arm64: resources.join("perch-aarch64"),
            wake_dir,
            build: build.to_owned(),
        }
    }

    /// 入れ直しても、利用者のデータは変わらない。
    pub fn install(&self, name: &str) -> io::Result<()> {
        let machine = run(shell(name, "uname -m", &[]), None)?;
        let program = match String::from_utf8_lossy(&machine.stdout).trim() {
            "aarch64" | "arm64" => &self.arm64,
            _ => &self.x64,
        };
        let program = std::fs::read(program)?;
        let script = format!(
            r#"set -e; {HOME}; mkdir -p "$d"; cat >"$d/perch.new"; chmod 755 "$d/perch.new"
mv -f "$d/perch.new" "$d/perch"
wake=$(wslpath -u "$1" 2>/dev/null || printf %s "$1")
said=0; "$d/perch" setup "$wake" || said=$?
printf %s "$2" >"$d/build"; exit $said"#
        );
        let wake = self.wake_dir.to_string_lossy();
        run(shell(name, &script, &[&wake, &self.build]), Some(&program)).map(drop)
    }

    /// シェルの設定と Hook も元へ戻す。
    pub fn remove(&self, name: &str) -> io::Result<()> {
        let script = format!(r#"{HOME}; [ ! -x "$d/perch" ] || "$d/perch" remove"#);
        run(shell(name, &script, &[]), None).map(drop)
    }

    /// 入っているか。止まっている WSL は起動してしまうので、利用者が開いた画面でだけ使う。
    pub fn is_installed(&self, name: &str) -> io::Result<bool> {
        let script = format!(r#"{HOME}; [ -x "$d/perch" ] && echo yes || echo no"#);
        let answer = run(shell(name, &script, &[]), None)?;
        Ok(String::from_utf8_lossy(&answer.stdout).trim() == "yes")
    }

    /// Hook を登録すると設定ファイルがどう変わるか。何も書かない。
    pub fn hook_change(&self, name: &str, cli: &str) -> io::Result<HookChange> {
        let shown = run(shell(name, &hooks("show"), &[cli]), None)?;
        Ok(serde_json::from_slice(&shown.stdout)?)
    }

    pub fn set_hooks(&self, name: &str, cli: &str, on: bool) -> io::Result<()> {
        let action = if on { "add" } else { "remove" };
        run(shell(name, &hooks(action), &[cli]), None).map(drop)
    }

    pub fn distributions(&self) -> io::Result<Vec<Distribution>> {
        let running = names(true)?;
        Ok(names(false)?
            .into_iter()
            .map(|name| Distribution {
                running: running.contains(&name),
                name,
            })
            .collect())
    }
}

impl Sources for Wsl {
    fn running(&self) -> io::Result<BTreeSet<String>> {
        names(true)
    }

    fn bridge(&self, name: &str) -> Command {
        let script = format!(
            r#"{HOME}; [ -x "$d/perch" ] || exit {NOT_INSTALLED}
[ "$(cat "$d/build" 2>/dev/null)" = "$1" ] || exit {OUTDATED}
exec "$d/perch" bridge"#
        );
        shell(name, &script, &[&self.build])
    }

    fn update(&self, name: &str) -> io::Result<()> {
        self.install(name)
    }
}

fn run(mut command: Command, input: Option<&[u8]>) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        pipe.write_all(input.unwrap_or_default())?;
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(output);
    }
    let said = decode(&output.stderr) + &decode(&output.stdout);
    Err(io::Error::other(said.trim().to_owned()))
}

/// `WSL_UTF8` を知らない古い `wsl.exe` は、自身の出力を UTF-16 で返す。
fn decode(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[1] == 0 {
        let units: Vec<u16> = bytes
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(windows)]
fn wsl() -> Command {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new("wsl.exe");
    // 指定しないと UTF-16 で届き、日本語で始まる文を見分けられない。
    command
        .creation_flags(CREATE_NO_WINDOW)
        .env("WSL_UTF8", "1");
    command
}

#[cfg(windows)]
fn shell(name: &str, script: &str, args: &[&str]) -> Command {
    let mut command = wsl();
    command
        .args([
            "--distribution",
            name,
            "--cd",
            "~",
            "--exec",
            "sh",
            "-c",
            script,
            "sh",
        ])
        .args(args);
    command
}

#[cfg(windows)]
fn names(running: bool) -> io::Result<BTreeSet<String>> {
    let mut command = wsl();
    command.args(["--list", "--quiet"]);
    if running {
        command.arg("--running");
    }
    // 1つもない時も失敗として終わるので、終了コードは見ない。
    let output = command.stdin(Stdio::null()).output()?;
    if !output.status.success() {
        return Ok(BTreeSet::new());
    }
    Ok(decode(&output.stdout)
        .lines()
        .map(|line| line.trim_matches(['\u{feff}', ' ', '\r']).to_owned())
        // Docker Desktop が内部で使うもので、利用者のシェルは入っていない。
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .collect())
}

#[cfg(not(windows))]
fn shell(_name: &str, script: &str, args: &[&str]) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", script, "sh"]).args(args);
    command
}

#[cfg(not(windows))]
fn names(_running: bool) -> io::Result<BTreeSet<String>> {
    Ok(BTreeSet::from(["local".to_owned()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 二つの文字コードの出力を読める() {
        let utf16: Vec<u8> = "Ubuntu\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode(&utf16), "Ubuntu\r\n");
        assert_eq!(decode("日本語".as_bytes()), "日本語");
    }
}
