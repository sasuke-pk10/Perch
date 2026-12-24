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

export const unfurl = (_: Element, { duration }: Options) => ({
  duration,
  easing: cubicOut,
  css: (t: number, u: number) =>
    `opacity: ${Math.min(1, t * 3)}; clip-path: inset(${u * 100}% 0 -60px 0 round 12px); transform: translateY(${u * 10}px)`,
});
