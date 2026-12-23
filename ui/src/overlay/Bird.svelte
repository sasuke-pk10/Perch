<script lang="ts">
  import type { SessionActivity } from '../inbox/protocol';

  interface Props {
    color: string;
    activity: SessionActivity;
    offline?: boolean;
    look?: 'bird' | 'dot';
    size?: number;
    /** 帯の外で単独で置く時に、足元の電線も描く。 */
    wire?: boolean;
  }
  let { color, activity, offline = false, look = 'bird', size = 20, wire = false }: Props = $props();
</script>

<!-- 足元（y=20）が電線。姿勢だけで状態が読めるようにし、色は PJ の区別に使う。 -->
<svg
  class={[look, activity, { offline }]}
  width={size}
  height={size * 1.4}
  viewBox="0 0 20 28"
  style:--plumage={color}
  aria-hidden="true"
>
  {#if wire}<path class="wire" d="M-4 20.6h28" />{/if}
  {#if look === 'dot'}
    <circle class="body" cx="10" cy="14.5" r="5" />
  {:else if activity === 'idle'}
    <g class="body">
      <path d="M3.2 14.6c0-4 3-6.8 6.8-6.8s6.8 2.8 6.8 6.6c0 3.4-2.8 5.6-6.6 5.6-4.2 0-7-2-7-5.4z" />
    </g>
    <path class="eye closed" d="M11.6 12.7q1.2 1 2.4 0" />
  {:else}
    <g class="body">
      <path d="M5.2 18.8 1 23.4l1.4.8 6.2-4.3c4.9.6 7.9-2.4 7.9-7V9.6l2.7-.9-2.8-1.3C15.7 5.3 14 4 12 4 9.3 4 7.7 5.9 7.5 8.5 7.2 11.9 5.2 14 5.2 18.8z" />
    </g>
    <circle class="eye" cx="13" cy="7.8" r="0.95" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    flex: none;
    overflow: visible;
  }
  .wire {
    stroke: var(--wire);
    stroke-width: 1.4;
    stroke-linecap: round;
  }
  .body {
    fill: var(--plumage);
    transform-box: view-box;
    transform-origin: 10px 20px;
    transition: transform calc(var(--t) * 420ms) var(--settle);
  }
  .eye {
    fill: var(--sky-lift);
    transform-box: view-box;
    transform-origin: 10px 20px;
    transition: transform calc(var(--t) * 420ms) var(--settle);
  }
  .closed {
    fill: none;
    stroke: var(--sky-lift);
    stroke-width: 1.1;
    stroke-linecap: round;
  }
  .working .body,
  .working .eye {
    animation: breathe calc(var(--t) * 2600ms) ease-in-out infinite;
  }
  .waiting .body,
  .waiting .eye {
    transform: translateY(-3px) scale(1.12);
    animation: hop calc(var(--t) * 620ms) var(--glide);
  }
  .failed .body,
  .failed .eye {
    transform: translateY(1px) rotate(180deg) scale(0.86);
  }
  .dot.idle .body {
    fill: none;
    stroke: var(--plumage);
    stroke-width: 2;
  }
  .offline .body {
    fill: var(--sky);
    stroke: var(--wire);
    stroke-width: 1.4;
    animation: none;
  }
  .offline .eye {
    fill: var(--wire);
    animation: none;
  }
  @keyframes breathe {
    50% {
      transform: scale(1.03, 0.94);
    }
  }
  @keyframes hop {
    0% {
      transform: none;
    }
    35% {
      transform: translateY(-9px) scale(1.06, 1.14);
    }
    65% {
      transform: translateY(-2px) scale(1.16, 1.04);
    }
  }
</style>
