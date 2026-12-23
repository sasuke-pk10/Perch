//! Claude Code の会話記録から、質問の直前の説明を取り出す。

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use serde_json::Value;

/// 記録は長い会話で大きくなる。直前の説明は末尾にあるので、そこだけを読む。
const TAIL: u64 = 512 * 1024;

pub fn words_before_question(path: &Path) -> io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(latest_words(&String::from_utf8_lossy(&bytes)))
}

fn latest_words(lines: &str) -> Option<String> {
    let mut words = Vec::new();
    for line in lines.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry["isSidechain"] == true {
            continue;
        }
        let parts = entry["message"]["content"].as_array();
        match entry["type"].as_str() {
            Some("assistant") => {
                let texts = parts.into_iter().flatten().rev();
                words.extend(
                    texts
                        .filter_map(|part| part["text"].as_str())
                        .map(str::to_owned),
                );
            }
            // 利用者の発言か、前のツールの結果まで戻ったら終わり。
            Some("user") => break,
            _ => {}
        }
    }
    words.reverse();
    let words = words.join("\n\n");
    (!words.trim().is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 質問の直前の説明だけを順番どおりに取り出す() {
        let lines = [
            r#"途中で切れた行"}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"前の話"}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"案は2つです。"}]}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"別の係"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"どちらにしますか。"},{"type":"tool_use"}]}}"#,
        ]
        .join("\n");
        assert_eq!(
            latest_words(&lines).as_deref(),
            Some("案は2つです。\n\nどちらにしますか。")
        );
    }
}
