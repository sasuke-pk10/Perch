import { cubicOut } from 'svelte/easing';

interface Options {
  duration: number;
}

/** 帯から持ち上がるように出て、同じ場所へ戻る。 */
export const lift = (_: Element, { duration }: Options) => ({
  duration,
  easing: cubicOut,
  css: (t: number, u: number) =>
    `opacity: ${Math.min(1, t * 2)}; transform-origin: 85% 100%; transform: translateY(${u * 28}px) scale(${1 - u * 0.05})`,
});

/** 斜め上から飛んできて、電線にとまる。去る時は同じ道を戻る。 */
export const alight = (_: Element, { duration }: Options) => ({
  duration,
  easing: cubicOut,
  css: (t: number, u: number) =>
    `opacity: ${Math.min(1, t * 2.5)}; transform: translate(${u * 16}px, ${u * -20}px) rotate(${u * -14}deg)`,
});

/** 鳥が来てから落ち着くまでと、去りきるまで。 */
export const ARRIVE = 1050;
export const LEAVE = 560;
/** 来る動きのうち、足が電線に着く時点。 */
const TOUCH = 0.56;
/** 足が着いた後の、電線のしなり。鳥も一緒に揺れる。 */
const sway = (after: number) => 3.6 * Math.exp(-3.6 * after) * Math.sin(2.6 * Math.PI * after);

interface Flight extends Options {
  /** 引っ込んでいる間は、頭の出し入れだけにする。 */
  under: boolean;
  delay?: number;
}

/** 左上から滑り込み、少し身を起こしてから、電線をしならせてとまる。 */
export const arrive = (_: Element, { duration, delay = 0, under }: Flight) => ({
  duration,
  delay,
  css: (t: number, u: number) => {
    if (under) return `transform: translateY(calc(var(--sink) + ${8 * u ** 4}px))`;
    const near = Math.min(1, t / TOUCH);
    const after = Math.max(0, (t - TOUCH) / (1 - TOUCH));
    const flap = 0.16 * Math.abs(Math.sin(near * Math.PI * 3)) * (1 - near);
    const squash = after > 0 ? 0.2 * Math.exp(-5 * after) * Math.sin(Math.PI * Math.min(1, after * 3 + 0.25)) : 0;
    const x = -38 * (1 - near) ** 1.5;
    const y = -30 * (1 - near) ** 1.4 - 5 * Math.sin(Math.PI * near) + sway(after);
    const turn = 20 * (1 - near) - 16 * near * Math.sin(Math.PI * near);
    return `opacity: ${Math.min(1, t * 7)}; transform-origin: 50% 71%;
      transform: translate(${x}px, ${y}px) rotate(${turn}deg) scale(${1 + squash * 0.8}, ${1 - flap - squash})`;
  },
});

/** 身を沈めてから、右上へ飛び立つ。 */
export const leave = (_: Element, { duration, under }: Flight) => ({
  duration,
  css: (_: number, u: number) => {
    if (under) return `transform: translateY(calc(var(--sink) + ${8 * Math.min(1, u * 2)}px))`;
    const crouch = Math.sin(Math.PI * Math.min(1, u / 0.3));
    const off = Math.max(0, (u - 0.24) / 0.76);
    return `opacity: ${1 - Math.max(0, off - 0.55) / 0.45}; transform-origin: 50% 71%;
      transform: translate(${36 * off ** 1.5}px, ${2 * crouch - 34 * off ** 0.9}px) rotate(${-18 * Math.min(1, off * 2)}deg) scale(${1 + crouch * 0.12}, ${1 - crouch * 0.18})`;
  },
});

/** 電線は、1羽目の足が着いた所から伸び、最後の1羽が飛び立つと縮む。止まり木だけが残る間を作らない。 */
export const stretch = (_: Element, { duration }: Options, { direction }: { direction: 'in' | 'out' | 'both' }) => ({
  duration,
  css: (t: number, u: number) => {
    if (direction === 'out') return `transform-origin: 50%; transform: scaleX(${1 - Math.min(1, Math.max(0, u - 0.2) / 0.5) ** 2})`;
    const after = Math.max(0, (t - TOUCH) / (1 - TOUCH));
    const reach = 1 - (1 - Math.min(1, after * 2.6)) ** 3;
    // 1羽目の足元から伸ばす。
    return `transform-origin: 12.5px 50%; transform: translateY(${sway(after)}px) scaleX(${reach})`;
  },
});

export const unfurl = (_: Element, { duration }: Options) => ({
  duration,
  easing: cubicOut,
  css: (t: number, u: number) =>
    `opacity: ${Math.min(1, t * 3)}; clip-path: inset(${u * 100}% 0 -60px 0 round 12px); transform: translateY(${u * 10}px)`,
});
