import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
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
}
export interface Anchor {
  monitor: Part;
  taskbar: Part;
  right: number;
  dark: boolean;
  covered: boolean;
}
export interface Distribution {
  name: string;
  running: boolean;
}

export const app = {
  settings: () => invoke<Settings>('settings'),
  saveSettings: (next: Settings) => invoke<void>('save_settings', { next }),
  onSettings: (handler: (next: Settings) => void) => listen<Settings>('settings', ({ payload }) => handler(payload)),
  anchor: () => invoke<Anchor | null>('anchor'),
  onAnchor: (handler: (next: Anchor | null) => void) => listen<Anchor | null>('anchor', ({ payload }) => handler(payload)),
  distributions: () => invoke<Distribution[]>('distributions'),
  isInstalled: (name: string) => invoke<boolean>('is_installed', { name }),
  install: (name: string) => invoke<void>('install', { name }),
  remove: (name: string) => invoke<void>('remove', { name }),
};

type ToUi = { type: 'message'; message: AgentMessage } | { type: 'lost' };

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
    listen({ message, lost }) {
      const listening = listen<ToUi>('agent', ({ payload }) => {
        if (payload.type === 'lost') lost();
        else message(named(payload.message));
      });
      void listening.then(() => invoke('attach'));
      return () => void listening.then((stop) => stop());
    },
    send: (message: UiMessage) => void invoke('send', { message }),
  };
}

export function desktopHost(): Host {
  return {
    takeFocus: () => void invoke('take_focus'),
    returnFocus: () => void invoke('return_focus'),
    openLink: (url) => void invoke('open_link', { url }),
    onClickOutside(handler) {
      const listening = listen('clicked-outside', handler);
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
