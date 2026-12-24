//! 複数の接続元（WSL のディストリビューション）を、1つの受信箱に見せる。

use std::collections::BTreeMap;

use perch_proto::{AgentMessage, Item, PROTOCOL_VERSION, Session};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "message", rename_all = "camelCase")]
pub enum ToUi {
    Message(AgentMessage),
    /// どれかの接続が切れた。つなぎ直すと、全体の `Snapshot` が届く。
    Lost,
    /// 続けてつなげない相手と、その理由。つながると空になる。
    Unreachable(BTreeMap<String, String>),
}

#[derive(Default)]
struct Source {
    online: bool,
    sessions: Vec<Session>,
    items: Vec<Item>,
}

#[derive(Default)]
pub struct Hub {
    sources: BTreeMap<String, Source>,
    /// 版が合わない相手がいる時の、その版。
    mismatch: BTreeMap<String, u32>,
    unreachable: BTreeMap<String, String>,
}

impl Hub {
    pub fn everything(&self) -> Vec<ToUi> {
        let sources = || self.sources.values();
        let snapshot = AgentMessage::Snapshot {
            protocol: *self.mismatch.values().next().unwrap_or(&PROTOCOL_VERSION),
            sessions: sources()
                .flat_map(|source| source.sessions.iter().cloned())
                .collect(),
            items: sources()
                .flat_map(|source| source.items.iter().cloned())
                .collect(),
        };
        let mut all = vec![ToUi::Message(snapshot)];
        if sources().any(|source| !source.online) {
            all.push(ToUi::Lost);
        }
        if !self.unreachable.is_empty() {
            all.push(ToUi::Unreachable(self.unreachable.clone()));
        }
        all
    }

    pub fn unreachable(&mut self, name: &str, reason: &str) -> Vec<ToUi> {
        let before = self.unreachable.insert(name.to_owned(), reason.to_owned());
        if before.as_deref() == Some(reason) {
            return Vec::new();
        }
        vec![ToUi::Unreachable(self.unreachable.clone())]
    }

    pub fn reached(&mut self, name: &str) -> Vec<ToUi> {
        match self.unreachable.remove(name) {
            Some(_) => vec![ToUi::Unreachable(self.unreachable.clone())],
            None => Vec::new(),
        }
    }

    pub fn receive(&mut self, name: &str, message: AgentMessage) -> Vec<ToUi> {
        if let AgentMessage::Snapshot {
            protocol,
            sessions,
            items,
        } = message
        {
            if protocol == PROTOCOL_VERSION {
                self.mismatch.remove(name);
            } else {
                self.mismatch.insert(name.to_owned(), protocol);
            }
            let source = Source {
                online: true,
                sessions,
                items,
            };
            self.sources.insert(name.to_owned(), source);
            return self.everything();
        }
        let Some(source) = self.sources.get_mut(name) else {
            return Vec::new();
        };
        match &message {
            AgentMessage::SessionChanged { session } => {
                upsert(&mut source.sessions, session, |known| &known.id);
            }
            AgentMessage::SessionEnded { session_id } => {
                source.sessions.retain(|session| session.id != *session_id);
                source.items.retain(|item| item.session_id != *session_id);
            }
            AgentMessage::ItemChanged { item } => {
                upsert(&mut source.items, item, |known| &known.id)
            }
            AgentMessage::ItemRemoved { item_id } => {
                source.items.retain(|item| item.id != *item_id);
            }
            AgentMessage::Snapshot { .. }
            | AgentMessage::Delivery { .. }
            | AgentMessage::Submitted { .. } => {}
        }
        vec![ToUi::Message(message)]
    }

    pub fn lost(&mut self, name: &str) -> Vec<ToUi> {
        match self.sources.get_mut(name) {
            Some(source) if source.online => {
                source.online = false;
                vec![ToUi::Lost]
            }
            _ => Vec::new(),
        }
    }

    /// 接続元がなくなった。動いていたセッションも一緒に終わっている。
    pub fn ended(&mut self, name: &str) -> Vec<ToUi> {
        self.mismatch.remove(name);
        match self.sources.remove(name) {
            Some(source) if source.online && source.sessions.is_empty() => Vec::new(),
            Some(_) => self.everything(),
            None => Vec::new(),
        }
    }

    /// 溜まっているものが何もないか。
    pub fn is_empty(&self) -> bool {
        self.sources.values().all(|source| source.items.is_empty())
    }

    pub fn source_of_item(&self, item_id: &str) -> Option<&str> {
        self.sources
            .iter()
            .find(|(_, source)| source.items.iter().any(|item| item.id == item_id))
            .map(|(name, _)| name.as_str())
    }

    pub fn session(&self, session_id: &str) -> Option<&Session> {
        self.sources
            .values()
            .flat_map(|source| &source.sessions)
            .find(|session| session.id == session_id)
    }
}

fn upsert<T: Clone>(list: &mut Vec<T>, next: &T, id: impl Fn(&T) -> &String) {
    match list.iter_mut().find(|known| id(known) == id(next)) {
        Some(known) => *known = next.clone(),
        None => list.push(next.clone()),
    }
}

#[cfg(test)]
mod tests {
    use perch_proto::{Cli, ItemDetail, SessionActivity};

    use super::*;

    fn snapshot(protocol: u32, name: &str) -> AgentMessage {
        AgentMessage::Snapshot {
            protocol,
            sessions: vec![Session {
                id: name.into(),
                cli: Cli::Claude,
                project: name.into(),
                cwd: "~".into(),
                activity: SessionActivity::Idle,
            }],
            items: vec![Item {
                id: format!("{name}-1"),
                session_id: name.into(),
                created_at: 0,
                summary: String::new(),
                body: None,
                replyable: true,
                resolved_in_terminal: None,
                detail: ItemDetail::Done,
            }],
        }
    }

    fn seen(messages: &[ToUi]) -> (u32, Vec<&str>, bool) {
        let ToUi::Message(AgentMessage::Snapshot {
            protocol, items, ..
        }) = &messages[0]
        else {
            panic!("{messages:?}")
        };
        (
            *protocol,
            items.iter().map(|item| item.id.as_str()).collect(),
            messages.contains(&ToUi::Lost),
        )
    }

    #[test]
    fn 二つの接続元の項目を合わせて見せ_返答先を見分ける() {
        let mut hub = Hub::default();
        hub.receive("Ubuntu", snapshot(PROTOCOL_VERSION, "a"));
        let all = hub.receive("Debian", snapshot(PROTOCOL_VERSION, "b"));
        assert_eq!(seen(&all), (PROTOCOL_VERSION, vec!["b-1", "a-1"], false));
        assert_eq!(hub.source_of_item("a-1"), Some("Ubuntu"));
        assert_eq!(hub.source_of_item("c-1"), None);
    }

    #[test]
    fn 片方が切れても項目は残り_終わったら消える() {
        let mut hub = Hub::default();
        hub.receive("Ubuntu", snapshot(PROTOCOL_VERSION, "a"));
        hub.receive("Debian", snapshot(PROTOCOL_VERSION, "b"));
        assert_eq!(hub.lost("Ubuntu"), [ToUi::Lost]);
        assert_eq!(hub.lost("Ubuntu"), []);
        assert_eq!(
            seen(&hub.everything()),
            (PROTOCOL_VERSION, vec!["b-1", "a-1"], true)
        );
        assert_eq!(
            seen(&hub.ended("Ubuntu")),
            (PROTOCOL_VERSION, vec!["b-1"], false)
        );
    }

    #[test]
    fn 版が合わない相手がいる間は_それが伝わる() {
        let mut hub = Hub::default();
        hub.receive("Ubuntu", snapshot(PROTOCOL_VERSION, "a"));
        assert_eq!(seen(&hub.receive("Debian", snapshot(99, "b"))).0, 99);
        assert_eq!(seen(&hub.ended("Debian")).0, PROTOCOL_VERSION);
    }
}
