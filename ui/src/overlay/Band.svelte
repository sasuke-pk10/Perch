<script lang="ts">
  import { flip } from 'svelte/animate';
  import { needsAnswer, pendingItems, type Inbox } from '../inbox/inbox';
  import type { Session } from '../inbox/protocol';
  import Bird from './Bird.svelte';
  import { alight } from './motion';

  interface Props {
    inbox: Inbox;
    colors: Record<string, string>;
    label: string;
    floating: boolean;
    quiet: boolean;
    expanded: boolean;
    speed: number;
    look: 'bird' | 'dot';
    onclick: () => void;
    onmenu: () => void;
  }
  let { inbox, colors, label, floating, quiet, expanded, speed, look, onclick, onmenu }: Props = $props();

  const pending = $derived(pendingItems(inbox));
  const calling = $derived(pending.some((item) => needsAnswer(item.kind)));
  /** 静かな帯でいつも眠っている鳥。どのエージェントでもない。 */
  const KEEPER = 'keeper';
  const seats = $derived.by((): Pick<Session, 'id' | 'project' | 'activity'>[] => {
    if (!quiet) return inbox.sessions;
    const callers = inbox.sessions.filter(({ id }) => pending.some((item) => item.sessionId === id));
    return [{ id: KEEPER, project: '', activity: callers.length > 0 ? 'working' : 'idle' }, ...callers];
  });
  const lost = $derived(inbox.connection === 'lost');
  let labelWidth = $state(0);
  let shown = $state('');
  $effect(() => {
    if (label) shown = label;
  });
</script>

<button
  class={['band', { solid: label || floating }]}
  aria-expanded={expanded}
  aria-label="Perchlet 稼働 {inbox.sessions.length}、未処理 {pending.length}{lost ? '、切断中' : ''}"
  {onclick}
  oncontextmenu={(event) => {
    event.preventDefault();
    onmenu();
  }}
>
  <span class="call" style:width="{label ? labelWidth : 0}px">
    <span class="words" bind:clientWidth={labelWidth}>{shown}</span>
  </span>
  <span class={['wire', { lost }]}>
    {#each seats as session (session.id)}
      <span class={['seat', { roomy: session.activity === 'waiting' || session.activity === 'failed' }]} animate:flip={{ duration: 260 * speed }}
        transition:alight={{ duration: quiet ? 520 * speed : 0 }}
      >
        <Bird color={colors[session.project] ?? 'var(--wire)'} activity={session.activity} {look} offline={lost} size={17} />
      </span>
    {:else}
      <span class="empty"></span>
    {/each}
  </span>
  {#if pending.length > 0}<span class={['count', { calling }]}>{pending.length}</span>{/if}
</button>

<style>
  .band {
    display: flex;
    align-items: center;
    height: 40px;
    padding: 0 8px;
    border-radius: 6px;
    transition: background calc(var(--t) * 140ms);
  }
  .band:hover,
  .band[aria-expanded='true'] {
    background: color-mix(in srgb, transparent, var(--ink) 8%);
  }
  /* 伸びてタスクバーのアイコンに重なる時と、ほかの窓に重なる時は、透かさない。 */
  .band.solid {
    background: var(--sky);
  }
  .call {
    overflow: hidden;
    transition: width calc(var(--t) * 520ms) var(--settle);
  }
  .words {
    display: inline-block;
    padding: 0 12px 0 4px;
    max-width: min(260px, 38vw);
    overflow: hidden;
    text-overflow: ellipsis;
    vertical-align: bottom;
    white-space: pre;
    font-weight: 700;
  }
  .wire {
    position: relative;
    display: flex;
    padding: 0 7px;
  }
  /* ふだんは寄り合って幅を取らず、呼んでいる鳥だけが場所を広げる。 */
  .seat {
    margin: 0 -3px;
    transition: margin calc(var(--t) * 420ms) var(--settle);
  }
  .roomy {
    margin: 0 1px;
  }
  .wire::after {
    content: '';
    position: absolute;
    inset: auto 0 6.4px;
    height: 1.5px;
    background: var(--wire);
    border-radius: 1px;
  }
  .wire.lost::after {
    background: repeating-linear-gradient(90deg, var(--wire) 0 4px, transparent 4px 8px);
  }
  .empty {
    width: 28px;
    height: 25px;
  }
  .count {
    min-width: 1.4em;
    margin-left: 6px;
    color: var(--ink-soft);
    font-weight: 700;
    text-align: center;
  }
  .calling {
    color: var(--call);
  }
</style>
