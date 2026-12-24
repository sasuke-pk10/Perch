import { expect, test } from 'vitest';
import type { Item } from '../inbox/protocol';
import { answerText } from './wording';

const base = { id: 'i', sessionId: 's', createdAt: 0, summary: '', replyable: true };
const question: Item = {
  ...base,
  kind: 'question',
  questions: [
    { header: '', text: '材料は？', multiSelect: true, options: [{ label: '豆' }, { label: '芋' }] },
    { header: '', text: '期限は？', multiSelect: false, options: [{ label: '今日' }] },
  ],
};
const plan: Item = { ...base, kind: 'plan' };
const approval: Item = { ...base, kind: 'approval', tool: 'Bash', command: 'ls' };

test('質問への答えは、選んだものと書いたものを質問ごとに並べる', () => {
  const answer = { type: 'selections' as const, selections: [{ optionIndexes: [0, 1], text: 'むぎ' }, { optionIndexes: [0] }] };
  expect(answerText(question, answer)).toBe('豆、芋、むぎ / 今日');
});

test('承認の返事は、押したボタンの言葉で示す', () => {
  expect(answerText(approval, { type: 'decision', approve: true })).toBe('許可');
  expect(answerText(approval, { type: 'decision', approve: false, feedback: '危ない' })).toBe('拒否: 危ない');
  expect(answerText(plan, { type: 'decision', approve: true })).toBe('承認');
  expect(answerText(plan, { type: 'decision', approve: false })).toBe('差し戻し');
});
