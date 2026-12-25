import type { Host, Part } from './host';

/** 見えている部分と、影が切れないように広げる幅。帯はタスクバーの隣のアイコンを押せるよう、広げない。 */
const sights: Record<string, [selector: string, margin: number]> = {
  band: ['.band:not(.under, .vacant), .band.dives', 0],
  flock: ['.band.flocking:not(.under)', 40],
  // もぐりきった後は、のぞいている所だけが残る。タスクバーの中では帯の下にはみ出すので、もぐる間も要る。
  peep: ['.peep', 0],
  list: ['.list', 28],
  peek: ['.peek', 28],
};
/** 動きが終わったとみなすまでの時間。 */
const SETTLES_IN = 700;
/** 鳥が跳ねたり飛び立ったりする間、帯の上に残す高さ。 */
const FLIGHT = 26;

/** 見えている部分を測り続け、変わった時だけ伝える。動いている間は、まだ出ているものが通った範囲も残す。 */
export function trackShape(root: HTMLElement, shape: Host['shape']): () => void {
  let settlesAt = 0;
  let frame = 0;
  let swept: Record<string, Part> = {};
  let last = '';

  function measure() {
    const now: Record<string, Part> = {};
    for (const [name, [selector, margin]] of Object.entries(sights)) {
      const rect = root.querySelector(selector)?.getBoundingClientRect();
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
    const open = 'peek' in parts ? 'peek' : 'list' in parts ? 'list' : null;
    // 受け取る側が実際の画素に直すので、倍率だけが変わった時も伝え直す。
    const next = JSON.stringify([parts, open, devicePixelRatio]);
    if (next === last) return;
    last = next;
    shape(Object.values(parts), open);
  }
  function step() {
    const moving = performance.now() < settlesAt;
    const now = measure();
    if (moving && now.band) now.band.top -= FLIGHT;
    const before = swept;
    swept = {};
    for (const [name, part] of Object.entries(now)) {
      const was = before[name] ?? part;
      swept[name] = {
        left: Math.min(was.left, part.left),
        top: Math.min(was.top, part.top),
        right: Math.max(was.right, part.right),
        bottom: Math.max(was.bottom, part.bottom),
      };
    }
    if (moving) {
      tell(swept);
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

  /** モニターを移ると座標が変わる。前の画面で通った範囲を足すと、広い範囲のクリックを奪う。 */
  function moved() {
    swept = {};
    start();
  }

  const changes = new MutationObserver(start);
  // 帯の置き場所は root の外側で決まるので、全体を見る。
  changes.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  window.addEventListener('resize', moved);
  start();
  return () => {
    changes.disconnect();
    window.removeEventListener('resize', moved);
    cancelAnimationFrame(frame);
  };
}
