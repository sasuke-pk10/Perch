//! 端末と CLI の間の中継。Perch からの注入は、端末の入力とは別の口から入る。

use std::{
    collections::VecDeque,
    io::{self, Read},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    time::{Duration, Instant},
};

use signal_hook::consts::{SIGCHLD, SIGHUP, SIGINT, SIGTERM, SIGWINCH};

use crate::{
    inject::Step,
    input::InputWatch,
    pty::{self, Change, Child, RawMode},
    screen::Screen,
};

const STDIN: RawFd = 0;
const STDOUT: RawFd = 1;
const PENDING_LIMIT: usize = 256 * 1024;
const LAST_OUTPUT_WITHIN: Duration = Duration::from_millis(100);
const LAST_OUTPUT_FOR: Duration = Duration::from_secs(1);

pub struct Injection {
    pub steps: Vec<Step>,
    /// 端末に書きかけがある時は、混ざらないよう書き込まない。
    pub keep_draft: bool,
    /// 過ぎたら残りを書かない。遅れた Enter が別の質問に答えてしまうのを防ぐ。
    pub write_by: Instant,
    pub reply: Sender<Outcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Written,
    DraftInTerminal,
    NotStarted,
    /// 期限までに書き終わらず、残りを捨てた。
    Unfinished,
}

pub struct Inbox {
    pub injections: Receiver<Injection>,
    /// 注入が届いたことを知らせる口。
    pub wake: UnixStream,
    /// 画面に選択肢が出ているか。
    pub choosing: Arc<AtomicBool>,
}

struct Writing {
    steps: VecDeque<Step>,
    /// 次の Step を書いてよい時刻。前の分を書き終えてから決まる。
    next_at: Option<Instant>,
    write_by: Instant,
    reply: Sender<Outcome>,
}

pub struct Relay<'a> {
    child: &'a Child,
    terminal: &'a RawMode,
    screen: &'a Screen,
    on_submit: &'a dyn Fn(),
    watch: InputWatch,
    choosing: Arc<AtomicBool>,
    pending: VecDeque<u8>,
    waiting: VecDeque<Injection>,
    writing: Option<Writing>,
    stdin_open: bool,
    output_open: bool,
}

pub struct Signals {
    pipe: UnixStream,
    hangups: [(libc::c_int, Arc<AtomicBool>); 3],
}

impl Signals {
    pub fn listen() -> io::Result<Self> {
        let (pipe, sender) = UnixStream::pair()?;
        pipe.set_nonblocking(true)?;
        let hangups =
            [SIGHUP, SIGINT, SIGTERM].map(|signal| (signal, Arc::new(AtomicBool::new(false))));
        // 印を付けてから起こすため、flag を pipe より先に登録する。
        for (signal, flag) in &hangups {
            signal_hook::flag::register(*signal, flag.clone())?;
        }
        for signal in [SIGCHLD, SIGWINCH, SIGHUP, SIGINT, SIGTERM] {
            signal_hook::low_level::pipe::register(signal, sender.try_clone()?)?;
        }
        Ok(Self { pipe, hangups })
    }
}

impl<'a> Relay<'a> {
    pub fn new(
        child: &'a Child,
        terminal: &'a RawMode,
        screen: &'a Screen,
        on_submit: &'a dyn Fn(),
    ) -> Self {
        Self {
            child,
            terminal,
            screen,
            on_submit,
            watch: InputWatch::default(),
            choosing: Arc::default(),
            pending: VecDeque::new(),
            waiting: VecDeque::new(),
            writing: None,
            stdin_open: true,
            output_open: true,
        }
    }

    /// CLI が終わるまで中継し、終了コードを返す。
    pub fn run(mut self, mut inbox: Inbox, mut signals: Signals) -> io::Result<u8> {
        self.choosing = inbox.choosing.clone();
        let master = self.child.master.as_raw_fd();
        pty::set_nonblocking(master)?;
        // 大きさを測ってから起動するまでの間の変更を取りこぼさない。
        let mut check_child = true;

        loop {
            if check_child && let Some(code) = self.after_signal(&signals)? {
                return Ok(code);
            }
            self.advance_injection();

            let watch_if = |on: bool, fd: RawFd| if on { fd } else { -1 };
            let read_stdin =
                self.stdin_open && self.writing.is_none() && self.pending.len() < PENDING_LIMIT;
            let mut events = libc::POLLIN;
            if !self.pending.is_empty() {
                events |= libc::POLLOUT;
            }
            let mut fds = [
                libc::pollfd {
                    fd: watch_if(read_stdin, STDIN),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: watch_if(self.output_open, master),
                    events,
                    revents: 0,
                },
                libc::pollfd {
                    fd: signals.pipe.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: inbox.wake.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            pty::poll(&mut fds, self.next_deadline())?;
            let [stdin, output, signal, wake] = fds.map(|fd| fd.revents);

            if output & libc::POLLOUT != 0 {
                self.flush();
            }
            if output & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                self.copy_output()?;
            }
            if stdin != 0 {
                self.copy_input();
            }
            if wake != 0 {
                drain(&mut inbox.wake);
                self.waiting.extend(inbox.injections.try_iter());
            }
            check_child = signal != 0;
            if check_child {
                drain(&mut signals.pipe);
            }
        }
    }

    fn after_signal(&mut self, signals: &Signals) -> io::Result<Option<u8>> {
        for (signal, raised) in &signals.hangups {
            if raised.swap(false, Ordering::Relaxed) {
                pty::signal(self.child, *signal);
            }
        }
        self.match_size();
        while let Some(change) = pty::poll_child(self.child.pid)? {
            match change {
                Change::Exited(code) => {
                    self.copy_last_output()?;
                    return Ok(Some(code));
                }
                // CLI が Ctrl+Z で止まったら、シェルへ戻れるよう自分も止まる。
                Change::Stopped => {
                    self.terminal.restore();
                    pty::stop_self();
                    self.terminal.apply()?;
                    self.match_size();
                    pty::signal(self.child, libc::SIGCONT);
                }
            }
        }
        Ok(None)
    }

    fn match_size(&self) {
        let master = self.child.master.as_raw_fd();
        if let (Ok(outer), Ok(inner)) = (pty::size_of(STDOUT), pty::size_of(master))
            && outer != inner
            && pty::resize(master, outer).is_ok()
        {
            self.screen.resize(outer);
        }
    }

    fn copy_input(&mut self) {
        let mut buffer = [0; 16 * 1024];
        match pty::read(STDIN, &mut buffer) {
            Ok(0) => self.stdin_open = false,
            Ok(count) => {
                let bytes = &buffer[..count];
                self.pending.extend(bytes);
                self.watch.choosing = self.choosing.load(Ordering::Relaxed);
                if self.watch.feed(bytes, Instant::now()) {
                    (self.on_submit)();
                }
                self.flush();
            }
            Err(error) if is_temporary(&error) => {}
            Err(_) => self.stdin_open = false,
        }
    }

    fn copy_output(&mut self) -> io::Result<()> {
        let mut buffer = [0; 64 * 1024];
        match pty::read(self.child.master.as_raw_fd(), &mut buffer) {
            Ok(0) => self.output_open = false,
            Ok(count) => {
                write_all(STDOUT, &buffer[..count])?;
                self.screen.output(&buffer[..count]);
            }
            Err(error) if is_temporary(&error) => {}
            // Linux では、相手側がすべて閉じると EIO になる。
            Err(_) => self.output_open = false,
        }
        Ok(())
    }

    fn copy_last_output(&mut self) -> io::Result<()> {
        let master = self.child.master.as_raw_fd();
        // 裏に残った子が出力を続けても、終了を待たせない。
        let until = Instant::now() + LAST_OUTPUT_FOR;
        while self.output_open && Instant::now() < until {
            let mut fds = [libc::pollfd {
                fd: master,
                events: libc::POLLIN,
                revents: 0,
            }];
            pty::poll(&mut fds, Some(LAST_OUTPUT_WITHIN))?;
            if fds[0].revents == 0 {
                break;
            }
            self.copy_output()?;
        }
        Ok(())
    }

    fn flush(&mut self) {
        while !self.pending.is_empty() {
            match pty::write(self.child.master.as_raw_fd(), self.pending.as_slices().0) {
                Ok(count) => drop(self.pending.drain(..count)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => self.pending.clear(),
            }
        }
    }

    fn advance_injection(&mut self) {
        let now = Instant::now();
        let at_boundary = self.watch.at_boundary(now);
        if self.writing.is_none()
            && let Some(next) = self
                .waiting
                .pop_front_if(|next| at_boundary || now >= next.write_by)
        {
            if now >= next.write_by {
                let _ = next.reply.send(Outcome::NotStarted);
            } else if next.keep_draft && self.watch.has_draft() {
                let _ = next.reply.send(Outcome::DraftInTerminal);
            } else {
                self.writing = Some(Writing {
                    steps: next.steps.into(),
                    next_at: None,
                    write_by: next.write_by,
                    reply: next.reply,
                });
            }
        }
        while let Some(writing) = &mut self.writing {
            let finished = self.pending.is_empty() && writing.steps.is_empty();
            if finished || now >= writing.write_by {
                let _ = writing.reply.send(if finished {
                    Outcome::Written
                } else {
                    Outcome::Unfinished
                });
                self.writing = None;
                return;
            }
            let Some(step) = writing.steps.front().filter(|_| self.pending.is_empty()) else {
                return;
            };
            if now < *writing.next_at.get_or_insert(now + step.wait) {
                return;
            }
            self.pending.extend(&step.bytes);
            writing.steps.pop_front();
            writing.next_at = None;
            self.flush();
        }
    }

    fn next_deadline(&self) -> Option<Duration> {
        if let Some(writing) = &self.writing {
            let next = writing.next_at.unwrap_or(writing.write_by);
            return Some(
                next.min(writing.write_by)
                    .saturating_duration_since(Instant::now()),
            );
        }
        (!self.waiting.is_empty()).then_some(Duration::from_millis(20))
    }
}

fn is_temporary(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    )
}

fn write_all(fd: RawFd, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match pty::write(fd, bytes) {
            Ok(count) => bytes = &bytes[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let mut fds = [libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                }];
                pty::poll(&mut fds, None)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn drain(pipe: &mut UnixStream) {
    let mut buffer = [0; 256];
    while matches!(pipe.read(&mut buffer), Ok(count) if count > 0) {}
}
