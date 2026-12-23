//! 端末の標準入力を覗き、利用者が送信した瞬間と、書きかけの有無を読み取る。
//! 入力そのものは変えない。Perch からの注入はここを通らない。

use std::time::{Duration, Instant};

/// 1つのキーが送る並びは続けて届く。これより空いたら、途中の並びは終わったとみなす。
const SEQUENCE_GAP: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    Csi,
    Ss3,
    /// OSC や DCS など、終端まで続く端末からの応答。
    Response {
        escape: bool,
    },
    /// 旧式のマウス通知の残りバイト数。
    Mouse(u8),
}

#[derive(Debug)]
pub struct InputWatch {
    state: State,
    params: Vec<u8>,
    pasting: bool,
    drafted: usize,
    after_backslash: bool,
    last_byte_at: Option<Instant>,
    /// 選択肢が出ている間の打鍵は選ぶためのもので、入力欄には残らない。
    pub choosing: bool,
}

impl Default for InputWatch {
    fn default() -> Self {
        Self {
            state: State::Ground,
            params: Vec::new(),
            pasting: false,
            drafted: 0,
            after_backslash: false,
            last_byte_at: None,
            choosing: false,
        }
    }
}

impl InputWatch {
    /// 読んだ分に、利用者の送信（Enter）が含まれていたかを返す。
    pub fn feed(&mut self, bytes: &[u8], now: Instant) -> bool {
        if self.sequence_expired(now) {
            self.state = State::Ground;
        }
        self.last_byte_at = Some(now);
        bytes
            .iter()
            .fold(false, |submitted, &byte| self.step(byte) | submitted)
    }

    pub fn has_draft(&self) -> bool {
        self.drafted > 0
    }

    /// ここで別の入力を挟んでも、利用者のキーや貼り付けを分断しないか。
    pub fn at_boundary(&self, now: Instant) -> bool {
        !self.pasting && (self.state == State::Ground || self.sequence_expired(now))
    }

    fn sequence_expired(&self, now: Instant) -> bool {
        self.last_byte_at
            .is_some_and(|last| now.duration_since(last) > SEQUENCE_GAP)
    }

    fn step(&mut self, byte: u8) -> bool {
        match self.state {
            State::Ground => return self.ground(byte),
            State::Escape => match byte {
                b'[' => {
                    self.params.clear();
                    self.state = State::Csi;
                }
                b'O' => self.state = State::Ss3,
                b']' | b'P' | b'_' | b'^' | b'X' => self.state = State::Response { escape: false },
                0x1b => {}
                // Alt+Enter は CLI では改行になる。
                b'\r' | b'\n' => {
                    self.draft();
                    self.state = State::Ground;
                }
                _ => self.state = State::Ground,
            },
            State::Ss3 => self.state = State::Ground,
            State::Response { escape } => {
                self.state = match byte {
                    0x07 => State::Ground,
                    b'\\' if escape => State::Ground,
                    _ => State::Response {
                        escape: byte == 0x1b,
                    },
                }
            }
            State::Mouse(left) => {
                self.state = if left > 1 {
                    State::Mouse(left - 1)
                } else {
                    State::Ground
                }
            }
            State::Csi if (0x40..=0x7e).contains(&byte) => {
                self.state = State::Ground;
                return self.csi(byte);
            }
            State::Csi => self.params.push(byte),
        }
        false
    }

    fn ground(&mut self, byte: u8) -> bool {
        let after_backslash = std::mem::replace(&mut self.after_backslash, byte == b'\\');
        match byte {
            0x1b => self.state = State::Escape,
            _ if self.pasting => self.draft(),
            // 行末の \ に続く Enter は、CLI では改行になる。
            b'\r' if after_backslash => self.draft(),
            b'\r' => return self.submit(),
            0x7f | 0x08 if !self.choosing => self.drafted = self.drafted.saturating_sub(1),
            // Ctrl+C と Ctrl+U は入力欄を空にする。
            0x03 | 0x15 => self.drafted = 0,
            // UTF-8 の2バイト目以降は、文字数に数えない。
            0x80..=0xbf => {}
            0x20.. => self.draft(),
            _ => {}
        }
        false
    }

    fn csi(&mut self, last: u8) -> bool {
        match (self.params.as_slice(), last) {
            (b"200", b'~') => self.pasting = true,
            (b"201", b'~') => self.pasting = false,
            (b"", b'M') => self.state = State::Mouse(3),
            // 拡張キー表現の Enter。修飾キー付きは改行、離した通知は無視する。
            (b"13" | b"13;1" | b"13;1:1", b'u') => return self.submit(),
            // 拡張キー表現の Ctrl+C と Ctrl+U。
            (b"99;5" | b"99;5:1" | b"117;5" | b"117;5:1", b'u') => self.drafted = 0,
            _ => {}
        }
        false
    }

    fn draft(&mut self) {
        if !self.choosing {
            self.drafted += 1;
        }
    }

    fn submit(&mut self) -> bool {
        self.drafted = 0;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn submits(input: &str) -> bool {
        InputWatch::default().feed(input.as_bytes(), Instant::now())
    }

    fn draft_after(input: &str) -> bool {
        let mut watch = InputWatch::default();
        watch.feed(input.as_bytes(), Instant::now());
        watch.has_draft()
    }

    #[test]
    fn enter_は送信になる() {
        assert!(submits("\r"));
        assert!(submits("はい\r"));
        assert!(submits("\x1b[13u"));
    }

    #[test]
    fn 改行の入力や端末からの応答は送信にならない() {
        for (what, input) in [
            ("貼り付けの中の改行", "\x1b[200~1行目\r2行目\x1b[201~"),
            ("Alt+Enter", "\x1b\r"),
            ("Shift+Enter", "\x1b[13;2u"),
            ("Enter を離した通知", "\x1b[13;1:3u"),
            ("行末の \\ に続く Enter", "続く\\\r"),
            ("Ctrl+J", "\n"),
            ("マウス", "\x1b[<0;13;13M"),
            ("旧式のマウス", "\x1b[M\r\r\r"),
            ("フォーカス通知", "\x1b[I\x1b[O"),
            ("カーソル位置の応答", "\x1b[13;1R"),
            ("色の応答", "\x1b]11;rgb:0000/\r0000\x1b\\"),
        ] {
            assert!(!submits(input), "{what}");
        }
    }

    #[test]
    fn 分かれて届いた並びもつなげて読む() {
        let mut watch = InputWatch::default();
        let now = Instant::now();
        assert!(!watch.feed(b"\x1b[20", now));
        assert!(!watch.at_boundary(now));
        assert!(!watch.feed(b"0~a\r", now));
        assert!(
            !watch.at_boundary(now + Duration::from_secs(5)),
            "貼り付けの途中"
        );
        assert!(!watch.feed(b"b\x1b[201~", now));
        assert!(watch.at_boundary(now));
        assert!(watch.feed(b"\r", now));
    }

    #[test]
    fn esc_を単独で押した後の_enter_は送信になる() {
        let mut watch = InputWatch::default();
        let now = Instant::now();
        watch.feed(b"\x1b", now);
        let later = now + Duration::from_millis(300);
        assert!(watch.at_boundary(later));
        assert!(watch.feed(b"\r", later));
    }

    #[test]
    fn 書きかけは送信か取り消しで消える() {
        assert!(draft_after("途中"));
        assert!(draft_after("\x1b[200~貼り付け\x1b[201~"));
        assert!(!draft_after("送る\r"));
        assert!(!draft_after("やめる\x03"));
        assert!(!draft_after("やめる\x1b[99;5u"));
        assert!(!draft_after("あ\x7f"));
        assert!(!draft_after("\x1b[A\x1b[B"), "矢印キー");
    }
}
