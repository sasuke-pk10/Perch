//! `perch bridge` の代わりに短いシェルスクリプトを使い、つなぎ直しの決まりを確かめる。
#![cfg(unix)]

use std::{
    collections::BTreeSet,
    fs, io,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

use perch_platform::{
    hub::ToUi,
    link::{self, Link, NOT_INSTALLED, OUTDATED, Sources},
};
use perch_proto::{AgentMessage, UiMessage};

const SNAPSHOT: &str = r#"echo '{"type":"snapshot","protocol":1,"sessions":[{"id":"s","cli":"claude","project":"p","cwd":"~","activity":"idle"}],"items":[{"id":"s-1","sessionId":"s","createdAt":0,"summary":"済","replyable":true,"kind":"done"}]}'"#;

#[derive(Clone, Default)]
struct Fake {
    running: Arc<Mutex<BTreeSet<String>>>,
    /// 接続のたびに、次のスクリプトを1つ使う。
    scripts: Arc<Mutex<Vec<String>>>,
    opened: Arc<AtomicU32>,
    updated: Arc<AtomicU32>,
}

impl Sources for Fake {
    fn running(&self) -> io::Result<BTreeSet<String>> {
        Ok(self.running.lock().unwrap().clone())
    }

    fn bridge(&self, _name: &str) -> Command {
        self.opened.fetch_add(1, Ordering::Relaxed);
        let mut scripts = self.scripts.lock().unwrap();
        let script = if scripts.is_empty() {
            "exit 0".to_owned()
        } else {
            scripts.remove(0)
        };
        let mut command = Command::new("sh");
        command.args(["-c", &script]);
        command
    }

    fn update(&self, _name: &str) -> io::Result<()> {
        self.updated.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

struct Setup {
    fake: Fake,
    link: Link,
    wake: PathBuf,
    shown: Receiver<ToUi>,
}

fn start(scripts: &[&str]) -> Setup {
    start_with(scripts, &["Ubuntu"], &[])
}

/// `running` は動いている WSL、`left` は起動前から残っている合図。
fn start_with(scripts: &[&str], running: &[&str], left: &[&str]) -> Setup {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let wake = std::env::temp_dir().join(format!("perch-wake-{}-{count}", std::process::id()));
    let fake = Fake::default();
    fs::create_dir_all(&wake).unwrap();
    for name in left {
        fs::write(wake.join(name), "").unwrap();
    }
    fake.running
        .lock()
        .unwrap()
        .extend(running.iter().map(|name| (*name).to_owned()));
    *fake.scripts.lock().unwrap() = scripts.iter().map(|script| (*script).to_owned()).collect();
    let (sender, shown) = mpsc::channel();
    let link = link::start(fake.clone(), wake.clone(), move |_, message| {
        let _ = sender.send(message);
    })
    .unwrap();
    Setup {
        fake,
        link,
        wake,
        shown,
    }
}

impl Setup {
    fn next(&self) -> ToUi {
        self.shown
            .recv_timeout(Duration::from_secs(8))
            .expect("知らせが来ない")
    }

    fn items(&self) -> usize {
        match self.next() {
            ToUi::Message(AgentMessage::Snapshot { items, .. }) => items.len(),
            other => panic!("{other:?}"),
        }
    }

    fn opened(&self) -> u32 {
        self.fake.opened.load(Ordering::Relaxed)
    }
}

#[test]
fn 異常に切れたらつなぎ直し_項目を受け取り直す() {
    let setup = start(&[
        &format!("{SNAPSHOT}; exit 1"),
        &format!("{SNAPSHOT}; cat >/dev/null"),
    ]);
    assert_eq!(setup.items(), 1);
    assert_eq!(setup.next(), ToUi::Lost);
    assert_eq!(setup.items(), 1);
}

#[test]
fn 正常に終わったら_次の合図までつながない() {
    let setup = start(&["exit 0", &format!("{SNAPSHOT}; cat >/dev/null")]);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.opened(), 1);
    fs::write(setup.wake.join("Ubuntu"), "").unwrap();
    assert_eq!(setup.items(), 1);
}

#[test]
fn 終わる間際の合図も取りこぼさない() {
    let setup = start(&["sleep 1.2", &format!("{SNAPSHOT}; cat >/dev/null")]);
    thread::sleep(Duration::from_millis(300));
    fs::write(setup.wake.join("Ubuntu"), "").unwrap();
    assert_eq!(setup.items(), 1);
}

#[test]
fn 止められた_wsl_は起こさず_項目も消す() {
    let setup = start(&[&format!("{SNAPSHOT}; exit 1")]);
    assert_eq!(setup.items(), 1);
    setup.fake.running.lock().unwrap().clear();
    assert_eq!(setup.next(), ToUi::Lost);
    assert_eq!(setup.items(), 0);
    assert_eq!(setup.opened(), 1);
}

#[test]
fn 入っていなければあきらめ_古ければ入れ替えてつなぐ() {
    let setup = start(&[&format!("exit {NOT_INSTALLED}")]);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.opened(), 1);

    let setup = start(&[
        &format!("exit {OUTDATED}"),
        &format!("{SNAPSHOT}; cat >/dev/null"),
    ]);
    assert_eq!(setup.items(), 1);
    assert_eq!(setup.fake.updated.load(Ordering::Relaxed), 1);
}

#[test]
fn 残っていた合図では_止まっている_wsl_を起こさない() {
    let setup = start_with(&[], &[], &["Ubuntu"]);
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(setup.opened(), 0);
}

#[test]
fn 続けてつなげなければ理由を見せ_つながれば消す() {
    let setup = start(&[
        "exit 1",
        "exit 1",
        "exit 1",
        &format!("{SNAPSHOT}; cat >/dev/null"),
    ]);
    let ToUi::Unreachable(names) = setup.next() else {
        panic!("理由が届かない");
    };
    assert!(names.contains_key("Ubuntu"));
    // 4秒後につなぎ直す。
    assert_eq!(setup.next(), ToUi::Unreachable(Default::default()));
    assert_eq!(setup.items(), 1);
}

#[test]
fn 返答は項目のある接続元へ届く() {
    let setup = start(&[&format!(
        "{SNAPSHOT}; read -r line; echo '{{\"type\":\"itemRemoved\",\"itemId\":\"s-1\"}}'; cat >/dev/null"
    )]);
    assert_eq!(setup.items(), 1);
    setup.link.send(UiMessage::Dismiss {
        item_id: "s-1".into(),
    });
    assert_eq!(
        setup.next(),
        ToUi::Message(AgentMessage::ItemRemoved {
            item_id: "s-1".into()
        })
    );
}
