//! 利用者のホームに見立てた場所で、導入と削除を確かめる。

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("perch-home-{}-{name}", std::process::id()));
        fs::create_dir_all(home.join("bin")).unwrap();
        Self(home)
    }

    fn perch(&self, args: &[&str]) {
        let status = Command::new(env!("CARGO_BIN_EXE_perch"))
            .args(args)
            .env("HOME", &self.0)
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    /// 設定ファイルを読み込んだシェルで実行した結果。
    fn shell(&self, shell: &str, rc: &str, script: &str) -> String {
        let output = Command::new(shell)
            .args(if shell == "bash" {
                ["-O", "expand_aliases"]
            } else {
                ["-o", "aliases"]
            })
            // 別名は、定義した後に解釈された行にだけ効く。
            .args(["-c", &format!(". ~/{rc}\neval {}", quote(script))])
            .env("HOME", &self.0)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.0.join("bin").display()),
            )
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn shells() -> impl Iterator<Item = (&'static str, &'static str)> {
    [("bash", ".bashrc"), ("zsh", ".zshrc")]
        .into_iter()
        .filter(|(shell, _)| Path::new("/bin").join(shell).exists())
}

#[test]
fn 導入して取り除くと_シェルの設定は元どおりになる() {
    let home = Home::new("round");
    home.write(".zshrc", "export A=1");
    home.write("dotfiles/bashrc", "export B=2\n");
    symlink("dotfiles/bashrc", home.0.join(".bashrc")).unwrap();
    home.write(".config/fish/config.fish", "");

    home.perch(&["setup", "/mnt/c/wake"]);
    home.perch(&["setup", "/mnt/c/wake"]);
    home.perch(&["hooks", "add", "antigravity"]);
    home.perch(&["hooks", "add", "kiro"]);
    assert_eq!(home.read(".zshrc").matches("# Perch").count(), 1);
    assert!(home.read(".zshrc").starts_with("export A=1\n"));
    assert!(home.0.join(".bashrc").is_symlink());
    assert_eq!(home.read(".local/share/perch/wake"), "/mnt/c/wake");
    assert!(home.0.join(".config/fish/conf.d/perch.fish").exists());

    home.perch(&["remove"]);
    assert_eq!(home.read(".zshrc"), "export A=1\n");
    assert_eq!(home.read("dotfiles/bashrc"), "export B=2\n");
    assert!(!home.0.join(".local/share/perch").exists());
    assert!(!home.0.join(".gemini/config/hooks.json").exists());
    assert!(!home.0.join(".kiro/hooks/perch.json").exists());
    assert!(!home.0.join(".config/fish/conf.d/perch.fish").exists());
    home.perch(&["remove"]);
}

#[test]
fn いつもの名前で_perch_を通り_別名も保たれる() {
    for (shell, rc) in shells() {
        let home = Home::new(shell);
        home.write("bin/claude", "#!/bin/sh\necho \"本物 $*\"\n");
        home.write("bin/codex", "#!/bin/sh\necho \"codex $*\"\n");
        home.write(rc, "alias codex='codex --yolo'\nalias agy='A=1 agy'\n");
        home.perch(&["setup", "/tmp"]);
        home.write(".local/share/perch/perch", "#!/bin/sh\necho \"perch $*\"\n");
        let seen = home.shell(shell, rc, "claude 'a b'\ncodex x\nalias agy");
        assert!(seen.contains("perch wrap claude a b\n"), "{shell}: {seen}");
        assert!(
            seen.contains("perch wrap codex --yolo x\n"),
            "{shell}: {seen}"
        );
        assert!(seen.contains("A=1 agy"), "{shell}: {seen}");
    }
}

#[test]
fn perch_が消えていても_cli_は起動する() {
    for (shell, rc) in shells() {
        let home = Home::new(&format!("gone-{shell}"));
        home.write("bin/claude", "#!/bin/sh\necho \"本物 $*\"\n");
        home.write(rc, "");
        home.perch(&["setup", "/tmp"]);
        let program = home.0.join(".local/share/perch/perch");
        assert!(home.shell(shell, rc, "claude a").contains("本物 a"));
        home.write(".local/share/perch/perch", "#!/bin/sh\nexit 1\n");
        let script = format!("rm {}\nclaude b", program.display());
        assert!(home.shell(shell, rc, &script).contains("本物 b"));
        fs::remove_dir_all(home.0.join(".local/share/perch")).unwrap();
        assert!(home.shell(shell, rc, "claude c").contains("本物 c"));
    }
}

#[test]
fn 利用者の関数や_仕掛けを通す別名には触らない() {
    for (shell, rc) in shells() {
        let home = Home::new(&format!("own-{shell}"));
        for name in ["claude", "codex", "agy", "kiro-cli"] {
            home.write(
                &format!("bin/{name}"),
                &format!("#!/bin/sh\necho \"{name} $TOKEN $*\"\n"),
            );
        }
        home.write("tools/kiro-cli", "#!/bin/sh\necho \"別の場所 $*\"\n");
        home.write(
            rc,
            "claude() { TOKEN=work command claude --mine \"$@\"; }\n\
             run() { command codex \"$@\"; }\n\
             alias codex=run\n\
             alias agy='command agy'\n\
             alias kiro-cli=~/tools/kiro-cli\n",
        );
        home.perch(&["setup", "/tmp"]);
        home.write(".local/share/perch/perch", "#!/bin/sh\necho \"perch $*\"\n");
        let seen = home.shell(shell, rc, "claude a\ncodex b\nagy c\nkiro-cli d");
        assert!(seen.contains("claude work --mine a\n"), "{shell}: {seen}");
        assert!(seen.contains("codex  b\n"), "{shell}: {seen}");
        assert!(seen.contains("agy  c\n"), "{shell}: {seen}");
        assert!(seen.contains("tools/kiro-cli d\n"), "{shell}: {seen}");
        assert_eq!(seen.matches("perch wrap").count(), 1, "{shell}: {seen}");
    }
}

#[test]
fn 変えられない設定があっても_ほかは終えてから知らせる() {
    let home = Home::new("locked");
    home.write(".bashrc", "");
    fs::write(home.0.join(".zshrc"), b"# \xc6\xfc\xcb\xdc\n").unwrap();
    let locked = home.0.join(".bashrc");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    // 管理者は読み取り専用でも書けるので、確かめられない。
    if fs::OpenOptions::new().write(true).open(&locked).is_ok() {
        return;
    }
    let run = |action: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_perch"))
            .args(action)
            .env("HOME", &home.0)
            .output()
            .unwrap()
    };
    let setup = run(&["setup", "/tmp"]);
    assert!(!setup.status.success());
    assert!(String::from_utf8_lossy(&setup.stderr).contains(".bashrc"));
    assert!(!home.0.join(".bashrc.perch-backup").exists());
    // 案内された行を利用者が足せば、次からは失敗にしない。
    let said = String::from_utf8_lossy(&setup.stderr).into_owned();
    let line = said
        .lines()
        .find(|line| line.starts_with("[ ! -r"))
        .unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&locked, format!("{line}\nexport A=1\n")).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(run(&["setup", "/tmp"]).status.success());
    fs::remove_file(&locked).unwrap();
    let text = fs::read(home.0.join(".zshrc")).unwrap();
    assert!(text.starts_with(b"# \xc6\xfc\xcb\xdc\n") && text.ends_with(b"# Perch\n"));
    assert!(run(&["remove"]).status.success());
    assert_eq!(
        fs::read(home.0.join(".zshrc")).unwrap(),
        b"# \xc6\xfc\xcb\xdc\n"
    );
}

#[test]
fn fish_でも_perch_を通り_利用者の関数は残る() {
    if Command::new("fish").arg("--version").output().is_err() {
        return;
    }
    let home = Home::new("fish");
    home.write(
        ".config/fish/functions/codex.fish",
        "function codex\n  echo 自作 $argv\nend\n",
    );
    home.perch(&["setup", "/tmp"]);
    home.write(".local/share/perch/perch", "#!/bin/sh\necho \"perch $*\"\n");
    let output = Command::new("fish")
        .args(["-i", "-c", "claude a; codex b"])
        .env("HOME", &home.0)
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    let seen = String::from_utf8_lossy(&output.stdout);
    assert!(
        seen.contains("perch wrap claude a") && seen.contains("自作 b"),
        "{output:?}"
    );
}
