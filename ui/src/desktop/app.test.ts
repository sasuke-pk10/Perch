import { expect, test } from 'vitest';
import type { Session } from '../inbox/protocol';
import { nameProject } from './app';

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
