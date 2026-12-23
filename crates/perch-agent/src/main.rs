use std::{ffi::OsString, process::ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|name| name.to_str()) {
        Some("wrap") => {
            let command: Vec<OsString> = args.collect();
            if command.is_empty() {
                return usage();
            }
            perch_agent::wrap::run(&command)
        }
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("使い方: perch wrap <コマンド> [引数...]");
    ExitCode::from(2)
}
