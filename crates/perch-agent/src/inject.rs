//! Perch からの返答を、CLI が読めるキー入力の並びへ変える。

use std::time::Duration;

use perch_proto::TerminalKey;

use crate::screen::Modes;

/// 貼り付けの直後の Enter は取りこぼされることがあるため、間を空ける。
pub const BEFORE_ENTER: Duration = Duration::from_millis(150);

#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub wait: Duration,
    pub bytes: Vec<u8>,
}

/// 複数行を貼り付けとして受け取れない状態。そのまま送ると1行目だけが送信される。
#[derive(Debug, PartialEq, Eq)]
pub struct CannotPaste;

pub fn text(text: &str, submit: bool, modes: Modes) -> Result<Vec<Step>, CannotPaste> {
    let text = printable(text);
    let bytes = if modes.bracketed_paste {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else if text.contains('\n') {
        return Err(CannotPaste);
    } else {
        text.into_bytes()
    };
    let mut steps = vec![Step {
        wait: Duration::ZERO,
        bytes,
    }];
    if submit {
        steps.extend(enter());
    }
    Ok(steps)
}

pub fn enter() -> Vec<Step> {
    vec![Step {
        wait: BEFORE_ENTER,
        bytes: b"\r".to_vec(),
    }]
}

pub fn key(key: TerminalKey, modes: Modes) -> Vec<Step> {
    let bytes: &[u8] = match (key, modes.application_cursor) {
        (TerminalKey::Up, false) => b"\x1b[A",
        (TerminalKey::Up, true) => b"\x1bOA",
        (TerminalKey::Down, false) => b"\x1b[B",
        (TerminalKey::Down, true) => b"\x1bOB",
        (TerminalKey::Enter, _) => b"\r",
        (TerminalKey::Escape, _) => b"\x1b",
    };
    vec![Step {
        wait: Duration::ZERO,
        bytes: bytes.to_vec(),
    }]
}

/// 制御文字が残ると、貼り付けを途中で終わらせて別の操作を送り込めてしまう。
fn printable(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASTE: Modes = Modes {
        bracketed_paste: true,
        application_cursor: false,
    };
    const PLAIN: Modes = Modes {
        bracketed_paste: false,
        application_cursor: false,
    };

    #[test]
    fn 複数行の日本語は貼り付けとして送り_enter_は別に送る() {
        let steps = text("1行目\r\n2行目", true, PASTE).unwrap();
        assert_eq!(steps[0].bytes, "\x1b[200~1行目\n2行目\x1b[201~".as_bytes());
        assert_eq!(steps[1].bytes, b"\r");
        assert!(steps[1].wait > Duration::ZERO);
    }

    #[test]
    fn 貼り付けの終わりを偽る文字列は無害になる() {
        let steps = text("安全\x1b[201~\r\x03rm", false, PASTE).unwrap();
        assert_eq!(steps[0].bytes, "\x1b[200~安全[201~\nrm\x1b[201~".as_bytes());
    }

    #[test]
    fn 貼り付けに対応しない状態では1行だけ送れる() {
        assert_eq!(
            text("はい", false, PLAIN).unwrap()[0].bytes,
            "はい".as_bytes()
        );
        assert_eq!(text("1\n2", true, PLAIN), Err(CannotPaste));
    }
}
