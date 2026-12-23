import { expect, test } from 'vitest';
import type { Session } from '../inbox/protocol';
import { twinHint } from '../overlay/wording';
import { addedLines, nameProject } from './app';

const session = (cwd: string): Session => ({ id: 's', cli: 'claude', project: 'api', cwd, activity: 'idle' });

test('PJ 名は、フォルダーの中で起動した時だけ、一番近いものが付く', () => {
  const projects = [
    { folder: '~/work/', name: '仕事' },
    { folder: '~/work/shop', name: 'お店' },
    { folder: '', name: '空' },
  ];
  expect(nameProject(session('~/work/shop/api'), projects).project).toBe('お店');
  expect(nameProject(session('~/work/shopping'), projects).project).toBe('仕事');
  expect(nameProject(session('~/works'), projects).project).toBe('api');
});

test('書き足す行だけを見せ、同じ文の行が増えた分も数える', () => {
  const change = { path: '', before: '{\n  "a": []\n}\n', after: '{\n  "a": [],\n  "perch": {\n  }\n}\n' };
  expect(addedLines(change)).toEqual(['  "a": [],', '  "perch": {', '  }']);
});

test('同じ名前で動いているものだけに、見分ける手がかりを添える', () => {
  const [here, there, twin] = [session('~/a/web'), session('~/b/web'), session('~/a/web')].map((entry, index) => ({
    ...entry,
    id: String(index),
  })) as [Session, Session, Session];
  expect(twinHint(here, [here])).toBe('');
  expect(twinHint(here, [here, there])).toBe('~/a/web');
  expect(twinHint(here, [here, { ...twin, cli: 'codex' }])).toBe('Claude Code');
  expect(twinHint(twin, [here, twin])).toBe('Claude Code 2');
});
