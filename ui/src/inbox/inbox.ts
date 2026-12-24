import {
  PROTOCOL_VERSION,
  type AgentMessage,
  type Answer,
  type DeliveryOutcome,
  type Item,
  type ItemKind,
  type Session,
} from './protocol';

export type Connection = 'connecting' | 'connected' | 'lost' | 'incompatible';

export interface Delivery {
  replyId: string;
  state: 'sending' | DeliveryOutcome;
  answer: Answer;
}

export interface Inbox {
  connection: Connection;
  sessions: Session[];
  items: Item[];
  deliveries: Record<string, Delivery>;
}

export const emptyInbox: Inbox = { connection: 'connecting', sessions: [], items: [], deliveries: {} };

export function receive(inbox: Inbox, message: AgentMessage): Inbox {
  switch (message.type) {
    case 'snapshot':
      if (message.protocol !== PROTOCOL_VERSION) return { ...emptyInbox, connection: 'incompatible' };
      return {
        connection: 'connected',
        sessions: message.sessions,
        items: message.items,
        deliveries: keepFor(message.items, inbox.deliveries),
      };
    case 'sessionChanged':
      return { ...inbox, sessions: upsert(inbox.sessions, message.session) };
    case 'sessionEnded':
      return withItems(
        { ...inbox, sessions: inbox.sessions.filter((session) => session.id !== message.sessionId) },
        inbox.items.filter((item) => item.sessionId !== message.sessionId),
      );
    case 'itemChanged':
      return { ...inbox, items: upsert(inbox.items, message.item) };
    case 'itemRemoved':
      return withItems(inbox, inbox.items.filter((item) => item.id !== message.itemId));
    case 'delivery':
      return settleDelivery(inbox, message.itemId, message.replyId, message.outcome);
    // どの窓で作業しているかの記録に使うもので、受信箱の中身は変わらない。
    case 'submitted':
      return inbox;
  }
}

export function replySent(inbox: Inbox, replyId: string, itemId: string, answer: Answer): Inbox {
  // ほかのモニターの帯へ伝えた知らせは、答えた帯にも戻ってくる。
  if (inbox.deliveries[itemId]?.replyId === replyId) return inbox;
  return withDelivery(inbox, itemId, { replyId, state: 'sending', answer });
}

function settleDelivery(inbox: Inbox, itemId: string, replyId: string, outcome: DeliveryOutcome): Inbox {
  const delivery = inbox.deliveries[itemId];
  if (delivery?.replyId !== replyId) return inbox;
  // ↑↓ などのキーは何度か送って選ぶため、届いても項目は解決しない。
  if (delivery.answer.type === 'key' && outcome === 'delivered') {
    const { [itemId]: _, ...deliveries } = inbox.deliveries;
    return { ...inbox, deliveries };
  }
  return withDelivery(inbox, itemId, { ...delivery, state: outcome });
}

export function disconnected(inbox: Inbox): Inbox {
  const deliveries = Object.fromEntries(
    Object.entries(inbox.deliveries).map(([itemId, delivery]): [string, Delivery] => [
      itemId,
      delivery.state === 'sending' ? { ...delivery, state: 'unconfirmed' } : delivery,
    ]),
  );
  return { ...inbox, connection: 'lost', deliveries };
}

export function canReply(inbox: Inbox, item: Item): boolean {
  return (
    inbox.connection === 'connected' &&
    item.replyable &&
    !isSettled(inbox, item) &&
    inbox.deliveries[item.id]?.state !== 'sending'
  );
}

export function isSettled(inbox: Inbox, item: Item): boolean {
  return item.resolvedInTerminal === true || inbox.deliveries[item.id]?.state === 'delivered';
}

export function needsAnswer(kind: ItemKind): boolean {
  return kind !== 'done' && kind !== 'error';
}

export function pendingItems(inbox: Inbox): Item[] {
  return inOrder(inbox.items.filter((item) => !isSettled(inbox, item)));
}

/** 返答を待たせているものは古い順、結果の知らせは新しい順。 */
export function inOrder(items: Item[]): Item[] {
  const rank = (item: Item) => (needsAnswer(item.kind) ? 0 : item.kind === 'error' ? 1 : 2);
  return items.toSorted(
    (a, b) => rank(a) - rank(b) || (rank(a) === 0 ? a.createdAt - b.createdAt : b.createdAt - a.createdAt),
  );
}

function withDelivery(inbox: Inbox, itemId: string, delivery: Delivery): Inbox {
  return { ...inbox, deliveries: { ...inbox.deliveries, [itemId]: delivery } };
}

function withItems(inbox: Inbox, items: Item[]): Inbox {
  return { ...inbox, items, deliveries: keepFor(items, inbox.deliveries) };
}

function keepFor(items: Item[], deliveries: Inbox['deliveries']): Inbox['deliveries'] {
  const ids = new Set(items.map((item) => item.id));
  return Object.fromEntries(Object.entries(deliveries).filter(([itemId]) => ids.has(itemId)));
}

function upsert<T extends { id: string }>(list: T[], next: T): T[] {
  return list.some((entry) => entry.id === next.id)
    ? list.map((entry) => (entry.id === next.id ? next : entry))
    : [...list, next];
}

/** 選んでいる印や経過時間だけの違いを除いて、同じことを尋ねている画面か。 */
export function asksSame(one: string[], other: string[]): boolean {
  const words = (rows: string[]) =>
    rows
      .flatMap((row) => row.split(/\s+/))
      .filter((word) => word && !/^[*❯›>\u2800-\u28ff]+$|^\(?\d[\dhm:.]*[s\d]\)?$/.test(word) || /^\d+$/.test(word))
      .join(' ');
  return words(one) === words(other);
}
