//! 疑似端末と端末設定の薄い包み。端末まわりの unsafe はここに閉じ込める。

use std::{
    ffi::OsString,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    process::{Command, Stdio},
};

use crate::screen::Size;

pub struct Child {
    /// CLI 本体ではなく、同じ終了コードで終わる見張り役の pid。
    pub pid: libc::pid_t,
    pub master: OwnedFd,
}

pub enum Change {
    Exited(u8),
    Stopped,
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

pub fn is_terminal(fd: RawFd) -> bool {
    unsafe { libc::isatty(fd) == 1 }
}

pub fn size_of(fd: RawFd) -> io::Result<Size> {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    check(unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) })?;
    Ok(Size {
        rows: size.ws_row,
        cols: size.ws_col,
    })
}

pub fn resize(fd: RawFd, size: Size) -> io::Result<()> {
    let size = winsize(size);
    check(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &size) }).map(drop)
}

fn winsize(size: Size) -> libc::winsize {
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// 新しい疑似端末を制御端末にして、コマンドを起動する。
/// `own_stderr` が偽なら、利用者がつないだ標準エラーをそのまま継がせる。
pub fn spawn(
    command: &[OsString],
    env: &[(&str, OsString)],
    size: Size,
    settings: Option<&libc::termios>,
    own_stderr: bool,
) -> io::Result<Child> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = winsize(size);
    let mut settings = settings.copied();
    let settings = settings
        .as_mut()
        .map_or(std::ptr::null_mut(), |settings| settings as *mut _);
    check(unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            settings,
            &raw mut size,
        )
    })?;
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    for fd in [&master, &slave] {
        check(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
    }

    let mut process = Command::new(&command[0]);
    process
        .args(&command[1..])
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(if own_stderr {
            Stdio::from(slave)
        } else {
            Stdio::inherit()
        });
    unsafe {
        process.pre_exec(|| {
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
            guard::split()
        });
    }
    let pid = process.spawn()?.id() as libc::pid_t;
    Ok(Child { pid, master })
}

pub fn poll_child(pid: libc::pid_t) -> io::Result<Option<Change>> {
    let mut status = 0;
    if check(unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG | libc::WUNTRACED) })? == 0 {
        return Ok(None);
    }
    Ok(change_from(status))
}

fn change_from(status: libc::c_int) -> Option<Change> {
    if libc::WIFEXITED(status) {
        Some(Change::Exited(libc::WEXITSTATUS(status) as u8))
    } else if libc::WIFSIGNALED(status) {
        Some(Change::Exited(128 + libc::WTERMSIG(status) as u8))
    } else if libc::WIFSTOPPED(status) {
        Some(Change::Stopped)
    } else {
        None
    }
}

/// CLI と同じセッションに残る見張り役。
///
/// 親が同じセッションにいないプロセスでは、OS が Ctrl+Z の停止信号を捨てる。
/// すると CLI は止まったつもりで固まるため、シェルの代わりに親として居続ける。
/// fork の後なので、ここではメモリー確保を伴わないシステムコールだけを使う。
mod guard {
    use std::{
        io,
        sync::atomic::{AtomicI32, Ordering},
    };

    use super::{Change, change_from, check};

    static CLI: AtomicI32 = AtomicI32::new(0);

    extern "C" fn forward(signal: libc::c_int) {
        let cli = CLI.load(Ordering::Relaxed);
        if cli > 0 {
            unsafe { libc::kill(-cli, signal) };
        }
    }

    /// CLI になる側だけが返る。見張り役は CLI と同じ終了コードで終わる。
    pub unsafe fn split() -> io::Result<()> {
        unsafe {
            let mut signals: libc::sigset_t = std::mem::zeroed();
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut signals);
            check(libc::sigprocmask(libc::SIG_BLOCK, &signals, &mut before))?;
            let cli = check(libc::fork())?;
            if cli == 0 {
                check(libc::setpgid(0, 0))?;
                check(libc::tcsetpgrp(0, libc::getpid()))?;
                check(libc::sigprocmask(
                    libc::SIG_SETMASK,
                    &before,
                    std::ptr::null_mut(),
                ))?;
                return Ok(());
            }
            CLI.store(cli, Ordering::Relaxed);
            for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                libc::signal(signal, forward as *const () as libc::sighandler_t);
            }
            // 中継用に登録した処理を、この複製では動かさない。
            for signal in [libc::SIGCHLD, libc::SIGWINCH] {
                libc::signal(signal, libc::SIG_DFL);
            }
            libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::sigprocmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
            // 起動の失敗を伝えるパイプを開いたままだと、親が起動の完了を待ち続ける。
            for fd in 3..libc::sysconf(libc::_SC_OPEN_MAX).clamp(256, 65536) as libc::c_int {
                libc::close(fd);
            }
            watch(cli)
        }
    }

    unsafe fn watch(cli: libc::pid_t) -> ! {
        unsafe {
            loop {
                let mut status = 0;
                if libc::waitpid(cli, &mut status, libc::WUNTRACED) == -1 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    libc::_exit(1);
                }
                match change_from(status) {
                    Some(Change::Exited(code)) => libc::_exit(code.into()),
                    Some(Change::Stopped) => {
                        libc::raise(libc::SIGSTOP);
                        libc::tcsetpgrp(0, cli);
                        libc::kill(-cli, libc::SIGCONT);
                    }
                    None => {}
                }
            }
        }
    }
}

/// 見張り役を通して、CLI のプロセスグループへ信号を送る。
pub fn signal(child: &Child, signal: libc::c_int) {
    unsafe { libc::kill(child.pid, signal) };
}

/// シェルへ戻るために自分も止まる。戻る先のシェルがなければ、止まらずに返る。
pub fn stop_self() {
    unsafe {
        if libc::getpgrp() != libc::getsid(0) {
            // スクリプトから起動された時は、同じジョブの親もそろって止まる必要がある。
            libc::kill(0, libc::SIGSTOP);
        }
    }
}

pub fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = check(unsafe { libc::fcntl(fd, libc::F_GETFL) })?;
    check(unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) }).map(drop)
}

pub fn read(fd: RawFd, buffer: &mut [u8]) -> io::Result<usize> {
    let count = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    if count < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(count as usize)
    }
}

pub fn write(fd: RawFd, bytes: &[u8]) -> io::Result<usize> {
    let count = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
    if count < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(count as usize)
    }
}

/// 負の fd は無視される。`timeout` が None なら、何か起きるまで待つ。
pub fn poll(fds: &mut [libc::pollfd], timeout: Option<std::time::Duration>) -> io::Result<()> {
    // 切り捨てると期限の直前に空回りするため、1ミリ秒足す。
    let timeout = timeout.map_or(-1, |wait| wait.as_millis().min(60_000) as i32 + 1);
    match check(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) }) {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            for fd in fds {
                fd.revents = 0;
            }
            Ok(())
        }
        result => result.map(drop),
    }
}

/// 端末を生の入力にし、手放す時に元へ戻す。
pub struct RawMode {
    fd: RawFd,
    original: libc::termios,
}

impl RawMode {
    pub fn enable(fd: RawFd) -> io::Result<Self> {
        let original = settings_of(fd)?;
        let raw = Self { fd, original };
        raw.apply()?;
        Ok(raw)
    }

    pub fn apply(&self) -> io::Result<()> {
        let mut raw = self.original;
        unsafe { libc::cfmakeraw(&mut raw) };
        check(unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &raw) }).map(drop)
    }

    pub fn restore(&self) {
        unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &self.original) };
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        self.restore();
    }
}

pub fn settings_of(fd: RawFd) -> io::Result<libc::termios> {
    let mut settings: libc::termios = unsafe { std::mem::zeroed() };
    check(unsafe { libc::tcgetattr(fd, &mut settings) })?;
    Ok(settings)
}
