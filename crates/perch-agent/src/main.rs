use std::{ffi::OsString, process::ExitCode, time::Duration};

use perch_agent::{bridge, hook, register, setup, wrap};
use perch_proto::Cli;

/// CLI を開き直す程度の間なら、つなぎ直さずに済ませる。
const GRACE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|name| name.to_str()) {
        Some("wrap") => {
            let command: Vec<OsString> = args.collect();
            if command.is_empty() {
                return usage();
            }
            wrap::run(&command)
        }
        Some("hook") => {
            let cli = match args.next().as_deref().and_then(|name| name.to_str()) {
                Some("claude") => Cli::Claude,
                Some("codex") => Cli::Codex,
                Some("antigravity") => Cli::Antigravity,
                Some("kiro") => Cli::Kiro,
                _ => return usage(),
            };
            hook::run(cli);
            ExitCode::SUCCESS
        }
        Some("bridge") => finish(bridge::run(grace())),
        Some("setup") => match args.next() {
            Some(wake) => finish(setup::setup(wake.as_ref())),
            None => usage(),
        },
        Some("remove") => finish(setup::remove()),
        Some("hooks") => finish(hooks(&args.collect::<Vec<_>>())),
        _ => usage(),
    }
}

fn finish(result: std::io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("perch: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `show` は、追加と削除で何が変わるかを JSON で出すだけで、何も書かない。
fn hooks(args: &[std::ffi::OsString]) -> std::io::Result<()> {
    let home = setup::Home::find()?.0;
    let words: Vec<_> = args.iter().filter_map(|arg| arg.to_str()).collect();
    let (action, cli) = match words[..] {
        [action, "antigravity"] => (action, Cli::Antigravity),
        [action, "kiro"] => (action, Cli::Kiro),
        _ => {
            return Err(std::io::Error::other(
                "hooks <show|add|remove> <antigravity|kiro>",
            ));
        }
    };
    match action {
        "show" => {
            println!("{}", register::adding(cli, &home)?.describe(cli));
            Ok(())
        }
        "add" => register::adding(cli, &home)?.apply(),
        "remove" => register::removing(cli, &home)?.apply(),
        _ => Err(std::io::Error::other(
            "show、add、remove のどれかを指定してください",
        )),
    }
}

fn grace() -> Duration {
    std::env::var("PERCH_BRIDGE_GRACE_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(GRACE, Duration::from_millis)
}

fn usage() -> ExitCode {
    eprintln!(
        "使い方: perch wrap <コマンド> [引数...] | hook <CLI> | bridge | setup <合図の置き場所> | remove | hooks <show|add|remove> <CLI>"
    );
    ExitCode::from(2)
}
