import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { AgentMessage, Session, UiMessage } from '../inbox/protocol';
import type { Host, Part } from '../overlay/host';
import type { Link } from '../overlay/link';

export interface ProjectName {
  folder: string;
  name: string;
}
export interface Settings {
  look: 'bird' | 'dot';
  volume: number;
  projects: ProjectName[];
  followScreen: boolean;
  autoCheck: boolean;
  checkEvery: 'sixHours' | 'day' | 'week';
}
export type UpdateReport = { current: string; checkedAt: number | null } & (
  | { state: 'notChecked' | 'notFromStore' | 'checking' | 'latest' | 'installing' | 'installed' }
  | { state: 'found'; problem: string | null }
  | { state: 'failed'; reason: string }
);
export interface Anchor {
  monitor: Part;
  taskbar: Part;
  right: number;
  room: number | null;
  dark: boolean;
  covered: boolean;
}
export interface Distribution {
  name: string;
  running: boolean;
}

export interface HookChange {
  path: string;
  before: string | null;
  after: string | null;
}

/** `listen` は、ほかの窓に宛てた知らせも受け取ってしまう。 */
const listenHere = <T>(event: string, handler: (payload: T) => void) =>
  getCurrentWebviewWindow().listen<T>(event, ({ payload }) => handler(payload));

export const app = {
  settings: () => invoke<Settings>('settings'),
  saveSettings: (next: Settings) => invoke<void>('save_settings', { next }),
  onSettings: (handler: (next: Settings) => void) => listen<Settings>('settings', ({ payload }) => handler(payload)),
  /** 全体を届け直してもらう。 */
  attach: () => invoke<void>('attach'),
  onAnchor(handler: (next: Anchor | null) => void) {
    let changed = false;
    const listening = listenHere<Anchor | null>('anchor', (next) => {
      changed = true;
      handler(next);
    });
    // 先に尋ねると、受け取りを始めるまでに変わった分を取りこぼし、次に変わるまで古い場所に残る。
    void listening
      .then(() => invoke<Anchor | null>('anchor'))
      .then((now) => {
        if (!changed) handler(now);
      });
    return listening;
  },
  /** ほかのモニターへ移る前に届く。移った後は、必ず `onAnchor` が続く。 */
  onLeave: (handler: () => void) => listenHere('leave', handler),
  updates: () => invoke<UpdateReport>('updates'),
  onUpdates: (handler: (next: UpdateReport) => void) => listen<UpdateReport>('updates', ({ payload }) => handler(payload)),
  checkUpdates: () => invoke<void>('check_updates'),
  installUpdate: () => invoke<void>('install_update'),
  /** 設定の、見せたい場所。 */
  onSection: (handler: (id: string) => void) => listenHere('section', handler),
  distributions: () => invoke<Distribution[]>('distributions'),
  isInstalled: (name: string) => invoke<boolean>('is_installed', { name }),
  install: (name: string) => invoke<void>('install', { name }),
  remove: (name: string) => invoke<void>('remove', { name }),
  hookChange: (name: string, cli: string) => invoke<HookChange>('hook_change', { name, cli }),
  setHooks: (name: string, cli: string, on: boolean) => invoke<void>('set_hooks', { name, cli, on }),
};

type ToUi =
  | { type: 'message'; message: AgentMessage }
  | { type: 'lost' }
  | { type: 'unreachable'; message: Record<string, string> };

/** 書き足される行。元からある行は、数を合わせて除く。 */
export function addedLines({ before, after }: HookChange): string[] {
  const known = (before ?? '').split('\n');
  return (after ?? '').split('\n').filter((line) => {
    const at = known.indexOf(line);
    if (at < 0) return line.trim() !== '';
    known.splice(at, 1);
    return false;
  });
}

/** 名前を付けたフォルダーのうち、一番近いものを使う。 */
export function nameProject(session: Session, projects: ProjectName[]): Session {
  const inside = projects
    .map(({ folder, name }) => ({ folder: folder.trim().replace(/\/+$/, ''), name: name.trim() }))
    .filter(({ folder, name }) => folder && name && `${session.cwd}/`.startsWith(`${folder}/`))
    .sort((a, b) => b.folder.length - a.folder.length)[0];
  return inside ? { ...session, project: inside.name } : session;
}

/** `projects` は、呼ぶたびにその時の設定を返す。 */
export function desktopLink(projects: () => ProjectName[]): Link {
  const named = (message: AgentMessage): AgentMessage => {
    if (message.type === 'snapshot') {
      return { ...message, sessions: message.sessions.map((session) => nameProject(session, projects())) };
    }
    if (message.type === 'sessionChanged') return { ...message, session: nameProject(message.session, projects()) };
    return message;
  };
  return {
    listen({ message, lost, unreachable }) {
      const listening = listen<ToUi>('agent', ({ payload }) => {
        if (payload.type === 'lost') lost();
        else if (payload.type === 'unreachable') unreachable?.(payload.message);
        else message(named(payload.message));
      });
      void listening.then(app.attach);
      return () => void listening.then((stop) => stop());
    },
    send: (message: UiMessage) => invoke<boolean>('send', { message }),
  };
}

export function desktopHost(): Host {
  return {
    takeFocus: () => void invoke('take_focus'),
    returnFocus: () => void invoke('return_focus'),
    openLink: (url) => void invoke('open_link', { url }),
    onClickOutside(handler) {
      const listening = listenHere('clicked-outside', handler);
      return () => void listening.then((stop) => stop());
    },
    openMenu: () => void invoke('open_menu'),
    onTuck(handler) {
      const listening = listenHere('tuck', handler);
      return () => void listening.then((stop) => stop());
    },
    tucked: (on) => void invoke('tucked', { on }),
    onSay(handler) {
      const listening = listenHere('say', handler);
      return () => void listening.then((stop) => stop());
    },
    shape(parts, open) {
      const real = (size: number) => size * devicePixelRatio;
      void invoke('shape', {
        open,
        parts: parts.map((part) => ({
          left: Math.floor(real(part.left)),
          top: Math.floor(real(part.top)),
          right: Math.ceil(real(part.right)),
          bottom: Math.ceil(real(part.bottom)),
        })),
      });
    },
  };
}
