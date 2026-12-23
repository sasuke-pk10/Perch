import {
  PROTOCOL_VERSION,
  type AgentMessage,
  type Answer,
  type DeliveryOutcome,
  type Item,
  type Session,
  type UiMessage,
} from '../inbox/protocol';
import type { Link, LinkHandlers } from '../overlay/link';
import { firstSessions, type Scenario } from './scenarios';

/** WSL 側の perch の代役。返答の届き方を外から選べる。 */
export class MockAgent implements Link {
  outcome: DeliveryOutcome = 'delivered';
  onlog: (line: string) => void = () => {};
  onjump: (session: Session) => void = () => {};
  #sessions = new Map<string, Session>();
  #items = new Map<string, Item>();
  #handlers: LinkHandlers | undefined;
  #online = true;
  #serial = 0;

  constructor() {
    this.#resetSessions();
  }

  listen(handlers: LinkHandlers) {
    this.#handlers = handlers;
    this.#sendSnapshot();
    return () => (this.#handlers = undefined);
  }

  send(message: UiMessage) {
    this.#handle(message);
    return Promise.resolve(true);
  }

  #handle(message: UiMessage) {
    if (message.type === 'dismiss') {
      this.#remove(message.itemId);
      return;
    }
    if (message.type === 'jump') {
      const session = this.#sessions.get(message.sessionId);
      if (session) this.onjump(session);
      return;
    }
    const { itemId, replyId, answer } = message;
    const item = this.#items.get(itemId);
    if (!item || !this.#online) return;
    const { outcome } = this;
    setTimeout(() => {
      this.#emit({ type: 'delivery', replyId, itemId, outcome });
      if (outcome === 'draftInTerminal' || outcome === 'notWritten') return;
      this.onlog(`${this.#sessions.get(item.sessionId)?.project} ← ${describe(item, answer)}`);
      if (outcome !== 'delivered') return;
      if (answer.type !== 'key') this.#settle(item);
      else if (answer.key === 'enter' || answer.key === 'escape') this.#settle(item, 200);
      else this.#moveChoice(itemId, answer.key === 'up' ? -1 : 1);
    }, 450);
  }

  play(scenario: Scenario) {
    const session = this.#sessions.get(scenario.sessionId);
    if (!session) return;
    const id = `item-${++this.#serial}`;
    const minutesAgo = scenario.minutesAgo ?? 0;
    const item: Item = {
      ...scenario.item,
      id,
      sessionId: session.id,
      createdAt: Date.now() - minutesAgo * 60_000,
    };
    this.#items.set(id, item);
    const activity = item.kind === 'done' ? 'idle' : item.kind === 'error' ? 'failed' : 'waiting';
    this.#change({ ...session, activity });
    this.#emit({ type: 'itemChanged', item });
  }

  answerInTerminal() {
    const item = [...this.#items.values()].find((entry) => !entry.resolvedInTerminal);
    if (!item) return;
    const resolved: Item = { ...item, resolvedInTerminal: true };
    this.#items.set(item.id, resolved);
    this.#emit({ type: 'itemChanged', item: resolved });
    this.#settle(resolved);
  }

  setOnline(online: boolean) {
    this.#online = online;
    if (online) this.#sendSnapshot();
    else this.#handlers?.lost();
  }

  reset() {
    this.#items.clear();
    this.#resetSessions();
    this.#sendSnapshot();
  }

  endAll() {
    for (const id of [...this.#sessions.keys()]) {
      this.#sessions.delete(id);
      this.#emit({ type: 'sessionEnded', sessionId: id });
    }
    this.#items.clear();
  }

  /** 画面の写しの「>」を、本物の選択画面のように動かす。 */
  #moveChoice(itemId: string, step: number) {
    const item = this.#items.get(itemId);
    if (item?.body?.type !== 'screen') return;
    const rows = item.body.rows;
    const from = rows.findIndex((row) => row.startsWith('> '));
    if (!/^ {2}\d\./.test(rows[from + step] ?? '')) return;
    const moved = rows.map((row, index) =>
      index === from ? `  ${row.slice(2)}` : index === from + step ? `> ${row.slice(2)}` : row,
    );
    const next: Item = { ...item, body: { type: 'screen', rows: moved } };
    this.#items.set(itemId, next);
    this.#emit({ type: 'itemChanged', item: next });
  }
  #settle(item: Item, after = 1400) {
    setTimeout(() => {
      this.#remove(item.id);
      const session = this.#sessions.get(item.sessionId);
      const waiting = [...this.#items.values()].some((entry) => entry.sessionId === item.sessionId);
      if (session && !waiting) this.#change({ ...session, activity: 'working' });
    }, after);
  }
  #remove(itemId: string) {
    this.#items.delete(itemId);
    this.#emit({ type: 'itemRemoved', itemId });
  }
  #change(session: Session) {
    this.#sessions.set(session.id, session);
    this.#emit({ type: 'sessionChanged', session });
  }
  #resetSessions() {
    this.#sessions = new Map(firstSessions.map((session) => [session.id, session]));
  }
  #sendSnapshot() {
    this.#emit({
      type: 'snapshot',
      protocol: PROTOCOL_VERSION,
      sessions: [...this.#sessions.values()],
      items: [...this.#items.values()],
    });
  }
  #emit(message: AgentMessage) {
    if (this.#online) this.#handlers?.message(message);
  }
}

function describe(item: Item, answer: Answer): string {
  switch (answer.type) {
    case 'text':
      return answer.text;
    case 'key':
      return `[${answer.key}]`;
    case 'decision':
      return (answer.approve ? '承認' : '拒否') + (answer.feedback ? `: ${answer.feedback}` : '');
    case 'selections':
      return answer.selections
        .map((selection, index) => {
          const options = item.kind === 'question' ? (item.questions[index]?.options ?? []) : [];
          const labels = selection.optionIndexes.map((option) => options[option]?.label ?? '');
          return [...labels, ...(selection.text ? [selection.text] : [])].join('、');
        })
        .join(' / ');
  }
}
