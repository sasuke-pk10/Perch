//! `perch hook`。CLI の Hook から呼ばれ、起きたことを `perch wrap` へ伝えて、すぐ終わる。
//! CLI の動きを変えないよう、失敗しても何も返さず、正常終了する。

use std::{
    env, fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::mpsc::Sender,
    thread,
    time::Duration,
};

use perch_proto::Cli;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{control::Socket, signal, wrap::SOCKET};

const WITHIN: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize, Deserialize)]
pub struct Notice {
    pub cli: Cli,
    pub event: Value,
}

pub fn run(cli: Cli) {
    let _ = notify(cli);
}

fn notify(cli: Cli) -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let event = serde_json::from_slice(&input)?;
    // 設定ファイルに登録した Hook は、Perch で包んでいない CLI からも呼ばれる。
    if let Some(response) = signal::response(cli, &event) {
        println!("{response}");
    }
    let Some(path) = env::var_os(SOCKET).filter(|path| !path.is_empty()) else {
        return Ok(());
    };
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(WITHIN))?;
    stream.write_all(&serde_json::to_vec(&Notice { cli, event })?)?;
    stream.shutdown(Shutdown::Write)
}

/// CLI とその子から見える、知らせを受けるだけの口。ここから返答は送れない。
pub fn listen(path: PathBuf, notices: Sender<Notice>) -> io::Result<Socket> {
    let listener = UnixListener::bind(&path)?;
    let socket = Socket { path };
    fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))?;
    thread::Builder::new().spawn(move || {
        // 起きた順に扱うため、1つずつ読む。
        for mut stream in listener.incoming().flatten() {
            let mut bytes = Vec::new();
            let _ = stream.set_read_timeout(Some(WITHIN));
            if stream.read_to_end(&mut bytes).is_ok()
                && let Ok(notice) = serde_json::from_slice(&bytes)
                && notices.send(notice).is_err()
            {
                return;
            }
        }
    })?;
    Ok(socket)
}
