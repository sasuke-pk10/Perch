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
    let line = format!("[ ! -r ~/{PLACE}/init.sh ] || . ~/{PLACE}/init.sh {MARK}");
    let shells = home.change_shells(|text| {
        // 利用者が自分で足した場所も、そのまま認める。
        if text
            .split(|byte| *byte == b'\n')
            .any(|known| known == line.as_bytes())
        {
            return text.to_vec();
        }
        let mut text = without_mark(text);
        if !text.is_empty() && !text.ends_with(b"\n") {
            text.push(b'\n');
        }
        text.extend(line.as_bytes());
        text.push(b'\n');
        text
    });
    if home.0.join(".config/fish").is_dir() {
        let fish = home.fish_file();
        fs::create_dir_all(fish.parent().unwrap_or(&home.0))?;
        fs::write(fish, fish_script())?;
    }
    shells.map_err(|error| {
        io::Error::other(format!(
            "{error}\nほかの準備は済んでいます。このシェルでも使うには、設定に次の行を足してください。\n{line}"
        ))
    })
}

pub fn remove() -> io::Result<()> {
    let home = Home::find()?;
    // 変えられない設定が1つあっても、ほかは取り除いてから知らせる。
    let shells = home.change_shells(without_mark);
    let hooks = [Cli::Antigravity, Cli::Kiro]
        .map(|cli| register::removing(cli, &home.0).and_then(|change| change.apply()));
    ignore_missing(fs::remove_file(home.fish_file()))?;
    ignore_missing(fs::remove_dir_all(home.place()))?;
    hooks.into_iter().chain([shells]).collect()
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

    /// 変えられないものがあっても、残りを変えてから知らせる。
    fn change_shells(&self, change: impl Fn(&[u8]) -> Vec<u8>) -> io::Result<()> {
        let failed: Vec<String> = self
            .shell_files()
            .iter()
            .filter_map(|rc| {
                let changed = fs::read(rc).and_then(|text| {
                    let next = change(&text);
                    if next == text {
                        return Ok(());
                    }
                    write_through(rc, &next)
                });
                changed
                    .err()
                    .map(|error| format!("{} を変えられませんでした: {error}", rc.display()))
            })
            .collect();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(failed.join("\n")))
        }
    }

    fn fish_file(&self) -> PathBuf {
        self.0.join(".config/fish/conf.d/perch.fish")
    }
}

/// 設定ファイルがリンクで管理されていても壊さないよう、置き換えずに中身を書く。
pub fn write_through(path: &Path, text: &[u8]) -> io::Result<()> {
    // 書けないファイルのそばに、控えだけを残さない。
    fs::OpenOptions::new().write(true).open(path)?;
    let backup = path.with_extension("perch-backup");
    fs::copy(path, &backup)?;
    fs::write(path, text)?;
    fs::remove_file(backup)
}

/// 文字コードが UTF-8 でない設定も壊さないよう、バイトのまま扱う。
fn without_mark(text: &[u8]) -> Vec<u8> {
    text.split_inclusive(|byte| *byte == b'\n')
        .filter(|line| {
            let line = String::from_utf8_lossy(line);
            !(line.trim_end().ends_with(MARK) && line.contains(PLACE))
        })
        .collect::<Vec<_>>()
        .concat()
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// いつものコマンド名のまま包む。別名は、同じ名前の CLI をそのまま指す時だけ中身ごと包む。
/// 利用者が作った関数や、ほかの仕掛けを通す別名は、包むと壊れるので触らない。
fn init_script() -> String {
    let commands = COMMANDS.join(" ");
    format!(
        r#"# Perchlet が作成。Perchlet の設定画面か ~/{PLACE}/perch remove で取り除ける。
if [ -n "$BASH_VERSION$ZSH_VERSION" ] && [ -x ~/{PLACE}/perch ]; then
  _perch_wrap() {{
    if [ -x ~/{PLACE}/perch ]; then ~/{PLACE}/perch wrap "$@"; else command "$@"; fi
  }}
  for _perch_cli in {commands}; do
    if _perch_alias=$(alias "$_perch_cli" 2>/dev/null) && [ -n "$_perch_alias" ]; then
      eval "_perch_alias=${{_perch_alias#*=}}"
      case "${{_perch_alias%% *}}" in
        "$_perch_cli" | /*/"$_perch_cli" | "~"/*/"$_perch_cli")
          case "$_perch_alias" in
            *[\;\&\|]*) ;;
            *) alias "$_perch_cli=_perch_wrap $_perch_alias" ;;
          esac ;;
      esac
    elif ! typeset -f "$_perch_cli" >/dev/null 2>&1; then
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
                "if not functions -q {name}\n  function {name}\n    if test -x ~/{PLACE}/perch\n      ~/{PLACE}/perch wrap {name} $argv\n    else\n      command {name} $argv\n    end\n  end\nend\n"
            )
        })
        .collect();
    format!("# Perchlet が作成。\nif status is-interactive\n{functions}end\n")
}
