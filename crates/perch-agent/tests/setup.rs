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
    assert_eq!(home.read(".zshrc").matches("# Perch").count(), 1);
    assert!(home.read(".zshrc").starts_with("export A=1\n"));
    assert!(home.0.join(".bashrc").is_symlink());
    assert_eq!(home.read(".local/share/perch/wake"), "/mnt/c/wake");
    assert!(home.0.join(".config/fish/conf.d/perch.fish").exists());

    home.perch(&["remove"]);
    assert_eq!(home.read(".zshrc"), "export A=1\n");
    assert_eq!(home.read("dotfiles/bashrc"), "export B=2\n");
    assert!(!home.0.join(".local/share/perch").exists());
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
