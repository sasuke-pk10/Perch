//! 端末画面の写し。中継を止めないよう別スレッドで解析し、ここが壊れても端末操作は続く。

use std::{
    io,
    num::NonZeroU16,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};

const QUEUE: usize = 256;
const ANSWER_WITHIN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub bracketed_paste: bool,
    pub application_cursor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub rows: Vec<String>,
    pub modes: Modes,
    /// 解析が追いつかず、途中の出力を捨てたことがあるか。
    pub lossy: bool,
}

enum Task {
    Output(Vec<u8>),
    Resize(Size),
    Snapshot(Sender<Snapshot>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

#[derive(Clone)]
pub struct Screen {
    tasks: SyncSender<Task>,
    lossy: Arc<AtomicBool>,
}

impl Screen {
    pub fn start(size: Size) -> io::Result<Self> {
        let (tasks, queue) = mpsc::sync_channel(QUEUE);
        let lossy = Arc::new(AtomicBool::new(false));
        let dropped = lossy.clone();
        thread::Builder::new().spawn(move || {
            let (rows, cols) = nonzero(size);
            let mut parser = vt100::Parser::new(rows, cols, 0);
            for task in queue {
                match task {
                    Task::Output(bytes) => parser.process(&bytes),
                    Task::Resize(size) => {
                        let (rows, cols) = nonzero(size);
                        parser.screen_mut().set_size(rows, cols);
                    }
                    Task::Snapshot(reply) => {
                        let _ =
                            reply.send(snapshot(parser.screen(), dropped.load(Ordering::Relaxed)));
                    }
                }
            }
        })?;
        Ok(Self { tasks, lossy })
    }

    pub fn output(&self, bytes: &[u8]) {
        self.offer(Task::Output(bytes.to_vec()));
    }

    pub fn resize(&self, size: Size) {
        self.offer(Task::Resize(size));
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let (reply, answer) = mpsc::channel();
        self.tasks.try_send(Task::Snapshot(reply)).ok()?;
        answer.recv_timeout(ANSWER_WITHIN).ok()
    }

    fn offer(&self, task: Task) {
        if let Err(TrySendError::Full(_)) = self.tasks.try_send(task) {
            self.lossy.store(true, Ordering::Relaxed);
        }
    }
}

fn snapshot(screen: &vt100::Screen, lossy: bool) -> Snapshot {
    let (_, cols) = screen.size();
    let mut rows: Vec<String> = screen
        .rows(0, cols.get())
        .map(|row| row.trim_end().to_owned())
        .collect();
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    Snapshot {
        rows,
        modes: Modes {
            bracketed_paste: screen.bracketed_paste(),
            application_cursor: screen.application_cursor(),
        },
        lossy,
    }
}

fn nonzero(size: Size) -> (NonZeroU16, NonZeroU16) {
    (
        NonZeroU16::new(size.rows).unwrap_or(vt100::Parser::DEFAULT_ROWS),
        NonZeroU16::new(size.cols).unwrap_or(vt100::Parser::DEFAULT_COLS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 日本語と代替画面を含む表示をそのまま読める() {
        let screen = Screen::start(Size { rows: 4, cols: 20 }).unwrap();
        screen.output("古い行\r\n\x1b[?1049h\x1b[H\x1b[?2004h❯ 1. りんご\r\n".as_bytes());
        screen.output("  2. ぶどう".as_bytes());
        let seen = screen.snapshot().unwrap();
        assert_eq!(seen.rows, ["❯ 1. りんご", "  2. ぶどう"]);
        assert!(seen.modes.bracketed_paste);
        assert!(!seen.lossy);
    }
}
