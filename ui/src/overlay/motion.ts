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

export const unfurl = (_: Element, { duration }: Options) => ({
  duration,
  easing: cubicOut,
  css: (t: number, u: number) =>
    `opacity: ${Math.min(1, t * 3)}; clip-path: inset(${u * 100}% 0 -60px 0 round 12px); transform: translateY(${u * 10}px)`,
});
