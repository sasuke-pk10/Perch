import { expect, test } from 'vitest';
import { seatFor } from './seat';

test('入るだけ空いていれば、タスクバーの中にとまる', () => {
  expect(seatFor(80, 80)).toBe('bar');
  expect(seatFor(200, 80)).toBe('bar');
});

test('アイコンに重なるなら、上の縁へ移る', () => {
  expect(seatFor(79, 80)).toBe('edge');
  expect(seatFor(-40, 80)).toBe('edge');
});

test('空きが分からない時は、アイコンを隠さない縁にとまる', () => {
  expect(seatFor(null, 10)).toBe('edge');
});

test('アイコンが並びきった画面でも、知らせて片付けた後は中へ戻る', () => {
  // Windows は並びきった後も 58px ほど空ける。1羽は 41px、件数が付くと 65px。
  const room = 52;
  expect([41, 159, 65, 41].map((width) => seatFor(room, width))).toEqual(['bar', 'edge', 'edge', 'bar']);
});
