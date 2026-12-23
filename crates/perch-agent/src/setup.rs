//! `perch setup` と `perch remove`。利用者のホームに置くものと、その取り除き方をここに集める。

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use perch_proto::Cli;

use crate::register;

const MARK: &str = "# Perch";
pub const PLACE: &str = ".local/share/perch";
const COMMANDS: [&str; 4] = ["claude", "agy", "codex", "kiro-cli"];

pub struct Home(pub PathBuf);

/// `wake` は、CLI が起動したことを Perch へ知らせるファイルの置き場所。
pub fn setup(wake: &Path) -> io::Result<()> {
    let home = Home::find()?;
    fs::create_dir_all(home.place())?;
    fs::write(
        home.place().join("wake"),
        wake.as_os_str().as_encoded_bytes(),
    )?;
    fs::write(home.place().join("init.sh"), init_script())?;
    for rc in home.shell_files() {
        let text = fs::read_to_string(&rc)?;
        let line = format!("[ ! -r ~/{PLACE}/init.sh ] || . ~/{PLACE}/init.sh {MARK}");
        if !text.lines().any(|known| known == line) {
            let text = without_mark(&text);
            let gap = if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            write_through(&rc, &format!("{text}{gap}{line}\n"))?;
        }
    }
    if home.0.join(".config/fish").is_dir() {
        let fish = home.fish_file();
        fs::create_dir_all(fish.parent().unwrap_or(&home.0))?;
        fs::write(fish, fish_script())?;
    }
    Ok(())
}

pub fn remove() -> io::Result<()> {
    let home = Home::find()?;
    for rc in home.shell_files() {
        let text = fs::read_to_string(&rc)?;
        let rest = without_mark(&text);
        if rest != text {
            write_through(&rc, &rest)?;
        }
    }
    // 読めない設定が1つあっても、ほかは取り除いてから知らせる。
    let hooks = [Cli::Antigravity, Cli::Kiro]
        .map(|cli| register::removing(cli, &home.0).and_then(|change| change.apply()));
    ignore_missing(fs::remove_file(home.fish_file()))?;
    ignore_missing(fs::remove_dir_all(home.place()))?;
    hooks.into_iter().collect()
}

/// CLI の起動を止めないよう、置けなくても何も言わない。
pub fn wake() {
    let dir = env::var_os("PERCH_WAKE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let recorded = fs::read_to_string(Home::find().ok()?.place().join("wake")).ok()?;
            Some(PathBuf::from(recorded))
        });
    // Mac での開発では、WSL の名前の代わりに local を使う。
    let name = env::var("WSL_DISTRO_NAME").unwrap_or_else(|_| "local".into());
    if let Some(dir) = dir {
        let _ = fs::write(dir.join(name), "");
    }
}

impl Home {
    pub fn find() -> io::Result<Self> {
        env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(|home| Self(home.into()))
            .ok_or_else(|| io::Error::other("ホームが分かりません"))
    }

    fn place(&self) -> PathBuf {
        self.0.join(PLACE)
    }

    fn shell_files(&self) -> Vec<PathBuf> {
        [".bashrc", ".zshrc"]
            .iter()
            .map(|name| self.0.join(name))
            .filter(|path| path.is_file())
            .collect()
    }

    fn fish_file(&self) -> PathBuf {
        self.0.join(".config/fish/conf.d/perch.fish")
    }
}

/// 設定ファイルがリンクで管理されていても壊さないよう、置き換えずに中身を書く。
pub fn write_through(path: &Path, text: &str) -> io::Result<()> {
    let backup = path.with_extension("perch-backup");
    fs::copy(path, &backup)?;
    fs::write(path, text)?;
    fs::remove_file(backup)
}

fn without_mark(text: &str) -> String {
    text.split_inclusive('\n')
        .filter(|line| !(line.trim_end().ends_with(MARK) && line.contains(PLACE)))
        .collect()
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// いつものコマンド名のまま包む。利用者が別名を付けていれば、その中身ごと包む。
fn init_script() -> String {
    let commands = COMMANDS.join(" ");
    format!(
        r#"# Perch が作成。Perch の設定画面か ~/{PLACE}/perch remove で取り除ける。
if [ -n "$BASH_VERSION$ZSH_VERSION" ] && [ -x ~/{PLACE}/perch ]; then
  _perch_wrap() {{
    if [ -x ~/{PLACE}/perch ]; then ~/{PLACE}/perch wrap "$@"; else command "$@"; fi
  }}
  for _perch_cli in {commands}; do
    if _perch_alias=$(alias "$_perch_cli" 2>/dev/null) && [ -n "$_perch_alias" ]; then
      eval "_perch_alias=${{_perch_alias#*=}}"
      case "$_perch_alias" in
        _perch_wrap\ * | *[\;\&\|\=]*) ;;
        *) alias "$_perch_cli=_perch_wrap $_perch_alias" ;;
      esac
    else
      eval "function $_perch_cli {{ _perch_wrap $_perch_cli \"\$@\"; }}"
    fi
  done
  unset _perch_cli _perch_alias
fi
"#
    )
}

fn fish_script() -> String {
    let functions: String = COMMANDS
        .iter()
        .map(|name| {
            format!(
                "function {name}\n  if test -x ~/{PLACE}/perch\n    ~/{PLACE}/perch wrap {name} $argv\n  else\n    command {name} $argv\n  end\nend\n"
            )
        })
        .collect();
    format!("# Perch が作成。\nif status is-interactive\n{functions}end\n")
}
