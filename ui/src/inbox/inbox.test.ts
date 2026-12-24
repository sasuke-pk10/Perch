import { describe, expect, test } from 'vitest';
import { asksSame, canReply, disconnected, emptyInbox, pendingItems, receive, replySent, type Inbox } from './inbox';
import { PROTOCOL_VERSION, type AgentMessage, type Answer, type Item, type Session } from './protocol';

const session: Session = { id: 's1', cli: 'claude', project: 'perch', cwd: '~/perch', activity: 'waiting' };
const done = (id: string, createdAt: number): Item => ({
  id, sessionId: 's1', createdAt, summary: id, replyable: true, kind: 'done',
});
const failed = (id: string, createdAt: number): Item => ({ ...done(id, createdAt), kind: 'error' });
const approval = (id: string, createdAt: number): Item => ({
  id, sessionId: 's1', createdAt, summary: id, replyable: true, kind: 'approval', tool: 'Bash', command: 'ls',
});
const snapshot = (...items: Item[]): AgentMessage => ({
  type: 'snapshot', protocol: PROTOCOL_VERSION, sessions: [session], items,
});
const connected = (...items: Item[]): Inbox => receive(emptyInbox, snapshot(...items));
const text: Answer = { type: 'text', text: 'はい' };
const ids = (inbox: Inbox) => pendingItems(inbox).map((item) => item.id);

describe('未処理の並び', () => {
  test('返答を待たせているものを古い順に先頭へ、エラー、新しい順の完了と続ける', () => {
    const inbox = connected(done('d1', 1), approval('a2', 5), done('d2', 9), approval('a1', 3), failed('e1', 2));
    expect(ids(inbox)).toEqual(['a1', 'a2', 'e1', 'd2', 'd1']);
  });

  test('端末で回答済みになった項目は未処理に数えず、返答もできない', () => {
    const answered: Item = { ...approval('a1', 1), resolvedInTerminal: true };
    const inbox = receive(connected(approval('a1', 1)), { type: 'itemChanged', item: answered });
    expect(ids(inbox)).toEqual([]);
    expect(canReply(inbox, answered)).toBe(false);
  });

  test('CLI が終了したら、そのセッションの項目も消える', () => {
    const inbox = receive(connected(approval('a1', 1)), { type: 'sessionEnded', sessionId: 's1' });
    expect(inbox.sessions).toEqual([]);
    expect(ids(inbox)).toEqual([]);
  });
});

describe('返答', () => {
  const item = approval('a1', 1);

  test('送信中は二重に返答できない', () => {
    const inbox = replySent(connected(item), 'r1', 'a1', text);
    expect(canReply(inbox, item)).toBe(false);
  });

  test('端末でだけ答えられる項目には返答できない', () => {
    const terminalOnly = { ...item, replyable: false };
    expect(canReply(connected(terminalOnly), terminalOnly)).toBe(false);
  });

  test('キーは届いても未処理に残り、続けて送れる', () => {
    const inbox = receive(replySent(connected(item), 'r1', 'a1', { type: 'key', key: 'down', screen: [] }), {
      type: 'delivery', replyId: 'r1', itemId: 'a1', outcome: 'delivered',
    });
    expect(ids(inbox)).toEqual(['a1']);
    expect(canReply(inbox, item)).toBe(true);
  });

  test('届いた返答の項目は未処理から外れる', () => {
    const inbox = receive(replySent(connected(item), 'r1', 'a1', text), {
      type: 'delivery', replyId: 'r1', itemId: 'a1', outcome: 'delivered',
    });
    expect(ids(inbox)).toEqual([]);
  });

  test.each(['unconfirmed', 'draftInTerminal', 'notWritten'] as const)('%s なら未処理に残り、もう一度返答できる', (outcome) => {
    const inbox = receive(replySent(connected(item), 'r1', 'a1', text), {
      type: 'delivery', replyId: 'r1', itemId: 'a1', outcome,
    });
    expect(ids(inbox)).toEqual(['a1']);
    expect(canReply(inbox, item)).toBe(true);
  });

  test('送り直した後に届いた古い返答の結果は無視する', () => {
    const resent = replySent(replySent(connected(item), 'r1', 'a1', text), 'r2', 'a1', text);
    const inbox = receive(resent, { type: 'delivery', replyId: 'r1', itemId: 'a1', outcome: 'unconfirmed' });
    expect(canReply(inbox, item)).toBe(false);
  });
});

test('別のモニターの帯で答えた項目も、届けば未処理から外れる', () => {
  const item = approval('a1', 1);
  const delivered: AgentMessage = { type: 'delivery', replyId: 'r1', itemId: 'a1', outcome: 'delivered' };
  const here = receive(replySent(connected(item), 'r1', 'a1', text), delivered);
  // 答えた帯にも同じ知らせが戻ってくる。結果より後に着いても、送信中には戻らない。
  expect(ids(replySent(here, 'r1', 'a1', text))).toEqual([]);
});

describe('接続', () => {
  const item = approval('a1', 1);

  test('切断中は項目を残したまま返答を止める', () => {
    const inbox = disconnected(connected(item));
    expect(ids(inbox)).toEqual(['a1']);
    expect(canReply(inbox, item)).toBe(false);
  });

  test('送信中に切断した返答は、再接続後に到達未確認として扱う', () => {
    const inbox = receive(disconnected(replySent(connected(item), 'r1', 'a1', text)), snapshot(item));
    expect(inbox.deliveries['a1']?.state).toBe('unconfirmed');
    expect(canReply(inbox, item)).toBe(true);
  });

  test('版が合わない相手の内容は取り込まない', () => {
    const inbox = receive(emptyInbox, { type: 'snapshot', protocol: 99, sessions: [session], items: [item] });
    expect(inbox.connection).toBe('incompatible');
    expect(ids(inbox)).toEqual([]);
  });
});

test('選んだ位置や経過時間が動いただけなら、同じことを尋ねている', () => {
  expect(asksSame(['rm a', '* Yes', '  No', '⠋ (9s)'], ['rm a', '  Yes', '* No', '⠙ (12s)'])).toBe(true);
  expect(asksSame(['rm build-1', '* Yes'], ['rm build-2', '* Yes'])).toBe(false);
  expect(asksSame(['kill 12'], ['kill 34'])).toBe(false);
});
