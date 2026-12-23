// crates/perch-proto から生成。直接編集せず、
// `UPDATE_PROTOCOL=1 cargo test -p perch-proto` で作り直す。

export const PROTOCOL_VERSION = 1;

export type Cli = "claude" | "antigravity" | "codex" | "kiro";

export type SessionActivity = "working" | "waiting" | "idle" | "failed";

export type Session = { id: string, cli: Cli, project: string, cwd: string, activity: SessionActivity, };

export type Body = { "type": "markdown", text: string, } | { "type": "screen", rows: Array<string>, };

export type QuestionOption = { label: string, description?: string, };

export type Question = { header: string, text: string, options: Array<QuestionOption>, multiSelect: boolean, };

export type ItemDetail = { "kind": "question", questions: Array<Question>, } | { "kind": "approval", tool: string, command: string, } | { "kind": "plan" } | { "kind": "waiting" } | { "kind": "done" } | { "kind": "error" };

export type Item = { id: string, sessionId: string, 
/**
 * UNIX 時刻（ミリ秒）。
 */
createdAt: number, summary: string, body?: Body, 
/**
 * false なら Perch からは返せず、端末でだけ答えられる。
 */
replyable: boolean, resolvedInTerminal?: boolean, } & ({ "kind": "question", questions: Array<Question>, } | { "kind": "approval", tool: string, command: string, } | { "kind": "plan" } | { "kind": "waiting" } | { "kind": "done" } | { "kind": "error" });

export type Selection = { optionIndexes: Array<number>, text?: string, };

export type TerminalKey = "up" | "down" | "enter" | "escape";

export type Answer = { "type": "selections", selections: Array<Selection>, } | { "type": "decision", approve: boolean, feedback?: string, } | { "type": "text", text: string, } | { "type": "key", key: TerminalKey, screen: Array<string>, };

export type DeliveryOutcome = "delivered" | "unconfirmed" | "draftInTerminal" | "notWritten";

export type AgentMessage = { "type": "snapshot", protocol: number, sessions: Array<Session>, items: Array<Item>, } | { "type": "sessionChanged", session: Session, } | { "type": "sessionEnded", sessionId: string, } | { "type": "itemChanged", item: Item, } | { "type": "itemRemoved", itemId: string, } | { "type": "delivery", replyId: string, itemId: string, outcome: DeliveryOutcome, } | { "type": "submitted", sessionId: string, };

export type UiMessage = { "type": "reply", replyId: string, itemId: string, answer: Answer, } | { "type": "dismiss", itemId: string, } | { "type": "jump", sessionId: string, };

export type ItemKind = Item['kind'];
