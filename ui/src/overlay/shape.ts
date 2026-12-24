import type { Host, Part } from './host';

/** 影が切れない程度に広げる。帯はタスクバーの隣のアイコンを押せるよう、広げない。 */
const margins: Record<string, number> = { band: 0, list: 28, peek: 28 };
/** 動きが終わったとみなすまでの時間。 */
const SETTLES_IN = 700;

/** 見えている部分を測り続け、変わった時だけ伝える。動いている間は、通った範囲をすべて残す。 */
export function trackShape(root: HTMLElement, shape: Host['shape']): () => void {
  let settlesAt = 0;
  let frame = 0;
  let swept: Record<string, Part> = {};
  let last = '';

  function measure() {
    const now: Record<string, Part> = {};
    for (const [name, margin] of Object.entries(margins)) {
      const rect = root.querySelector(`.${name}`)?.getBoundingClientRect();
      if (!rect || rect.width === 0) continue;
      now[name] = {
        left: rect.left - margin,
        top: rect.top - margin,
        right: rect.right + margin,
        // 一覧の下の余白は、帯の両隣のタスクバーを隠してしまう。
        bottom: rect.bottom + (name === 'list' ? 12 : margin),
      };
    }
    return now;
  }
  function tell(parts: Record<string, Part>) {
    const open = 'list' in parts || 'peek' in parts;
    // 受け取る側が実際の画素に直すので、倍率だけが変わった時も伝え直す。
    const next = JSON.stringify([parts, open, devicePixelRatio]);
    if (next === last) return;
    last = next;
    shape(Object.values(parts), open);
  }
  function step() {
    const now = measure();
    for (const [name, part] of Object.entries(now)) {
      const before = swept[name] ?? part;
      swept[name] = {
        left: Math.min(before.left, part.left),
        top: Math.min(before.top, part.top),
        right: Math.max(before.right, part.right),
        bottom: Math.max(before.bottom, part.bottom),
      };
    }
    if (performance.now() < settlesAt) {
      tell({ ...swept });
      frame = requestAnimationFrame(step);
    } else {
      frame = 0;
      swept = {};
      tell(now);
    }
  }
  function start() {
    settlesAt = performance.now() + SETTLES_IN;
    frame ||= requestAnimationFrame(step);
  }

  const changes = new MutationObserver(start);
  // 帯の置き場所は root の外側で決まるので、全体を見る。
  changes.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  window.addEventListener('resize', start);
  start();
  return () => {
    changes.disconnect();
    window.removeEventListener('resize', start);
    cancelAnimationFrame(frame);
  };
}
