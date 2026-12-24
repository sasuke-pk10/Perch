import { getContext, setContext } from 'svelte';

/** 見えている部分。ウィンドウの左上を原点とする CSS の画素。 */
export interface Part {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** Perch を載せている側（ブラウザか Windows）に頼むこと。 */
export interface Host {
  /** 入力欄を使う直前に呼ぶ。それまで作業していた場所を覚えておく。 */
  takeFocus(): void;
  /** 作業していた場所へフォーカスを返す。 */
  returnFocus(): void;
  openLink(url: string): void;
  onClickOutside(handler: () => void): () => void;
  /** 帯を右クリックした時のメニューを出す。 */
  openMenu(): void;
  /** 帯を伸ばして知らせたい、ひとことが届いた。 */
  onSay(handler: (words: string) => void): () => void;
  /** 見えている部分が変わった。`open` は、一覧か Peek が開いているか。 */
  shape(parts: Part[], open: boolean): void;
}

const key = Symbol('host');
export const provideHost = (host: Host) => setContext(key, host);
export const useHost = () => getContext<Host>(key);

export function browserHost(): Host {
  const isPerch = (target: EventTarget | null) => target instanceof Element && target.closest('.perch') !== null;
  let worked: HTMLElement | undefined;
  document.addEventListener('focusin', ({ target }) => {
    if (target instanceof HTMLElement && !isPerch(target)) worked = target;
  });
  return {
    takeFocus() {},
    returnFocus() {
      if (isPerch(document.activeElement)) worked?.focus();
    },
    openLink: (url) => void window.open(url, '_blank', 'noopener'),
    onClickOutside(handler) {
      const listener = ({ target }: PointerEvent) => {
        if (!isPerch(target)) handler();
      };
      window.addEventListener('pointerdown', listener);
      return () => window.removeEventListener('pointerdown', listener);
    },
    openMenu() {},
    onSay: () => () => {},
    shape() {},
  };
}
