<script lang="ts">
  import { untrack } from 'svelte';
  import { flip } from 'svelte/animate';
  import { needsAnswer, pendingItems, type Inbox } from '../inbox/inbox';
  import Bird from './Bird.svelte';
  import { ARRIVE, arrive, LEAVE, leave, stretch } from './motion';
  import type { Seat } from './seat';

  interface Props {
    inbox: Inbox;
    colors: Record<string, string>;
    label: string;
    floating: boolean;
    seat: Seat;
    /** ほかのモニターへ飛び立っているか。 */
    away: boolean;
    /** 引っ込んで、頭だけのぞかせているか。 */
    under: boolean;
    /** 鳥も知らせもなく、何も出さないか。 */
    vacant: boolean;
    /** WSL につながらず、一覧で理由を伝えたいか。 */
    troubled: boolean;
    /** 伸びきった時の幅。縮んでいる間は、まだ占めている幅。 */
    width: number;
    expanded: boolean;
    speed: number;
    look: 'bird' | 'dot';
    onclick: () => void;
    ontuck: () => void;
    onmenu: () => void;
  }
  let { inbox, colors, label, floating, seat, away, under, vacant, troubled, width = $bindable(), expanded, speed, look, onclick, ontuck, onmenu }: Props = $props();

  const PADDING = 8;
  /** 鳥を下へ引ける幅と、もぐる幅。 */
  const PULL = 14;
  const DIVES_AT = 8;
  const DIVE = 900;
  /** 何羽も続けて来る時の間。 */
  const STAGGER = 90;

  const pending = $derived(pendingItems(inbox));
  const calling = $derived(pending.some((item) => needsAnswer(item.kind)));
  const lost = $derived(inbox.connection === 'lost');
  let labelWidth = $state(0);
  let callWidth = $state(0);
  let restWidth = $state(0);
  let shown = $state('');
  $effect(() => {
    if (label) shown = label;
  });
  $effect(() => {
    // 帯が隠れている間は 0 になる。その幅で居場所を決めると、出し直した時にアイコンへ重なる。
    if (restWidth === 0) return;
    width = PADDING * 2 + restWidth + Math.max(callWidth, label ? labelWidth : 0);
  });

  let pulled = $state(0);
  let pullingFrom: number | undefined;
  let flicked = false;
  function pull(event: PointerEvent) {
    if (pullingFrom !== undefined) pulled = Math.min(PULL, Math.max(0, event.clientY - pullingFrom));
  }
  function release() {
    // もぐり終わるまで pulled が残るので、頭を押した時まで払ったと見なさない。
    if (pullingFrom === undefined) return;
    pullingFrom = undefined;
    flicked = pulled >= DIVES_AT;
    // もぐる動きは、引いた所から始める。
    if (flicked) ontuck();
    else pulled = 0;
  }

  /** もぐる、飛び出す間だけ付ける。引っ込んでいる間に来た鳥や、出し直した帯で、同じ動きを始めない。 */
  let motion = $state<'dives' | 'pops'>();
  let wasUnder = false;
  $effect.pre(() => {
    if (under === wasUnder) return;
    wasUnder = under;
    motion = under ? 'dives' : 'pops';
    if (!under) pulled = 0;
    const timer = setTimeout(
      () => {
        motion = undefined;
        pulled = 0;
      },
      untrack(() => (DIVE + inbox.sessions.length * 45) * speed),
    );
    return () => clearTimeout(timer);
  });

  /** 鳥が来る間と去る間は、帯の外まで飛ぶ。 */
  let flocking = $state(false);
  const count = $derived(inbox.sessions.length);
  let flock = 0;
  /** いまいる鳥のうち、先に来ていた数。新しい鳥は、WSL の名前の順で、先にいた鳥の前に入ることもある。 */
  let earlier = $state(0);
  let wire: HTMLElement | undefined;
  $effect.pre(() => {
    if (count === flock) return;
    const added = Math.max(0, count - flock);
    earlier = count - added;
    // 去る鳥は場所を取らないので、電線の長さを保つ。鳥がその場に留まるよう、画面が変わる前に決める。
    if (wire) wire.style.minWidth = count === 0 ? `${wire.offsetWidth}px` : '';
    flock = count;
    flocking = true;
    const flight = added > 0 ? ARRIVE + added * STAGGER : LEAVE;
    const timer = setTimeout(
      () => {
        flocking = false;
        if (wire) wire.style.minWidth = '';
      },
      untrack(() => flight * speed),
    );
    return () => clearTimeout(timer);
  });
</script>

<button
  class={['band', seat, { solid: label || floating || (seat === 'edge' && pending.length > 0), away, under, vacant, flocking, pulling: pulled > 0 && !under }, motion]}
  inert={vacant}
  style:--padding="{PADDING}px"
  style:--pulled="{pulled}px"
  style:--dive="calc(var(--t) * {DIVE}ms)"
  aria-expanded={expanded}
  aria-label="Perchlet{under ? ' 引っ込んでいます。押すと戻ります。' : ''} 稼働 {inbox.sessions.length}、未処理 {pending.length}{lost ? '、切断中' : ''}"
  onpointerdown={(event) => {
    flicked = false;
    if (event.button !== 0 || under) return;
    pullingFrom = event.clientY;
    event.currentTarget.setPointerCapture(event.pointerId);
  }}
  onpointermove={pull}
  onpointerup={release}
  onpointercancel={release}
  onclick={() => {
    // 下へ払った後にも、押した知らせが届く。
    if (!flicked) onclick();
  }}
  oncontextmenu={(event) => {
    event.preventDefault();
    onmenu();
  }}
>
  <span class="call" style:width="{label ? labelWidth : 0}px" bind:clientWidth={callWidth}>
    <span class="words" bind:clientWidth={labelWidth}>{shown}</span>
  </span>
  <span class="rest" bind:clientWidth={restWidth}>
    <span class="wire" bind:this={wire}>
      {#each inbox.sessions as session, index (session.id)}
        <span
          class={['seat', look, session.activity, { roomy: session.activity === 'waiting' || session.activity === 'failed' }]}
          style:--order={index}
          animate:flip={{ duration: 260 * speed }}
        >
          <!-- 引っ込んでいる間は、のぞく高さがそろうよう、待ちや失敗の姿勢にしない。 -->
          <span
            class="flight"
            in:arrive={{ duration: ARRIVE * speed, delay: Math.max(0, index - earlier) * STAGGER * speed, under }}
            out:leave={{ duration: LEAVE * speed, under }}
          ><Bird color={colors[session.project]!} activity={under && session.activity !== 'idle' ? 'working' : session.activity} {look} offline={lost} size={17} /></span>
        </span>
      {:else}
        {#if troubled}
          <!-- 眠る姿は、色がないと鳥に見えない。 -->
          <span class={['seat', look, 'working']} style:--order={0}><span class="flight"><Bird color="" activity="working" {look} offline size={17} /></span></span>
        {/if}
      {/each}
      {#if inbox.sessions.length > 0}
        <span class={['line', { lost }]} in:stretch={{ duration: ARRIVE * speed }} out:stretch={{ duration: LEAVE * speed }}></span>
      {:else if troubled}
        <!-- 色のない鳥は飛んで来ないので、電線も同時に出し入れする。 -->
        <span class={['line', { lost }]}></span>
      {/if}
      {#if under && (inbox.sessions.length > 0 || troubled)}<span class="peep"></span>{/if}
    </span>
    {#if pending.length > 0}<span class={['count', { calling }]}>{pending.length}</span>{/if}
  </span>
</button>

<style>
  /* 電線は足元の線で、上端が .wire の下端から --foot のところに来る。縁では、そこをタスクバーの上端に重ねる。 */
  .band {
    --move: calc(var(--t) * 460ms) var(--settle);
    /* 高さ 23.8px の鳥を、帯の中央に置く。 */
    --perched: 8.1px;
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    height: 40px;
    padding: 0 var(--padding);
    transition:
      height var(--move),
      padding var(--move);
  }
  .band.edge {
    height: 32px;
    padding-bottom: var(--foot);
  }
  .band::before {
    content: '';
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: 6px;
    transition:
      background calc(var(--t) * 140ms),
      opacity calc(var(--t) * 200ms);
  }
  .band.edge::before {
    bottom: var(--foot);
    border-radius: 6px 6px 0 0;
  }
  .band:hover::before,
  .band[aria-expanded='true']::before {
    background: color-mix(in srgb, transparent, var(--ink) 8%);
  }
  /* 伸びた時、浮かべる時、縁にいて未処理がある時は、透かさない。 */
  .band.solid::before {
    background: var(--sky);
  }
  .band.edge.solid::before {
    box-shadow: inset 0 0 0 1px var(--sky-sink);
  }
  .call {
    overflow: hidden;
    transition:
      width calc(var(--t) * 520ms) var(--settle),
      opacity calc(var(--t) * 200ms);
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
  .rest {
    display: flex;
    align-self: stretch;
    align-items: center;
  }
  .wire {
    position: relative;
    display: flex;
    align-self: flex-end;
    margin-bottom: var(--perched);
    padding: 0 7px;
    transition: margin var(--move);
  }
  .edge .wire {
    margin-bottom: calc(var(--foot) * -1);
  }
  .flight {
    display: block;
    transition:
      transform calc(var(--t) * 420ms) var(--glide) calc(var(--t) * var(--order) * 45ms),
      opacity calc(var(--t) * 220ms) calc(var(--t) * var(--order) * 45ms);
  }
  /* ふだんは寄り合って幅を取らず、呼んでいる鳥だけが場所を広げる。 */
  .seat {
    margin: 0 -3px;
    transition: margin calc(var(--t) * 420ms) var(--settle);
  }
  .roomy {
    margin: 0 1px;
  }
  .line {
    position: absolute;
    inset: auto 0 calc(var(--foot) - 1.5px);
    height: 1.5px;
    background: var(--wire);
    border-radius: 1px;
    transition: opacity calc(var(--t) * 200ms);
  }
  .line.lost {
    background: repeating-linear-gradient(90deg, var(--wire) 0 4px, transparent 4px 8px);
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
  /* 飛び立つ時は斜め上へ去り、着いた先では同じ道を戻る。 */
  .away .flight {
    /* 窓が移る前に、何羽いても消えきる。overlay.rs の TAKE_OFF（260ms）に合わせる。 */
    transition-delay: calc(var(--t) * min(var(--order) * 45ms, 40ms));
    opacity: 0;
    transform: translate(16px, -20px) rotate(-14deg);
  }
  .pulling .flight {
    transform: translateY(var(--pulled));
    transition: none;
  }

  /* 引っ込めると、縁や画面の下端（鳥の絵の下から --cut 上）を境に、頭だけを残して隠れる。 */
  .band {
    --cut: calc(-1 * var(--perched) - var(--rise));
  }
  .band.edge {
    --cut: var(--foot);
  }
  .seat {
    /* 絵の上から頭のてっぺんまでと、のぞかせる高さ。 */
    --head: 3.4px;
    --peek: 6px;
    --sink: calc(23.8px - var(--cut) - var(--head) - var(--peek));
    --late: calc(var(--t) * var(--order) * 45ms);
  }
  .seat.idle {
    --head: 6.6px;
    --peek: 5px;
  }
  .seat.dot {
    --head: 8px;
    --peek: 4px;
  }
  .under {
    pointer-events: none;
  }
  .under .seat {
    clip-path: inset(-60px -30px var(--cut));
  }
  .under .flight {
    transform: translateY(var(--sink));
  }
  .dives .seat {
    animation: hide var(--dive) var(--late) backwards;
  }
  .dives .flight {
    animation: dive var(--dive) var(--late) backwards;
  }
  .under:has(.peep:hover) .flight {
    transform: translateY(calc(var(--sink) - 2px));
  }
  .pops .flight {
    animation: pop calc(var(--t) * 620ms) var(--late) backwards;
  }
  .pops .seat {
    animation: show calc(var(--t) * 620ms) var(--late) backwards;
  }
  /* 押すと戻る所。窓の形にも使うので、頭の大きさにとどめる。 */
  .peep {
    position: absolute;
    inset: auto 4px var(--cut);
    height: 7px;
    pointer-events: auto;
  }
  .away.under .flight {
    transform: translateY(calc(var(--sink) + 8px));
  }
  @keyframes hide {
    0%,
    34% {
      clip-path: inset(-60px -30px);
    }
    35% {
      clip-path: inset(-60px -30px var(--cut));
    }
  }
  @keyframes show {
    0%,
    54% {
      clip-path: inset(-60px -30px var(--cut));
    }
    55%,
    100% {
      clip-path: inset(-60px -30px);
    }
  }
  @keyframes dive {
    0% {
      transform: translateY(var(--pulled));
      animation-timing-function: cubic-bezier(0.2, 0.7, 0.4, 1);
    }
    24% {
      transform: translateY(-10px) rotate(-8deg);
      animation-timing-function: ease-in-out;
    }
    34% {
      transform: translateY(-9px) rotate(24deg);
      animation-timing-function: cubic-bezier(0.6, 0, 0.9, 0.6);
    }
    56% {
      transform: translateY(calc(var(--sink) + 9px)) rotate(18deg);
    }
    57%,
    78% {
      transform: translateY(calc(var(--sink) + 9px));
      animation-timing-function: cubic-bezier(0.3, 1.5, 0.6, 1);
    }
  }
  @keyframes pop {
    0% {
      transform: translateY(var(--sink));
    }
    18% {
      transform: translateY(calc(var(--sink) + 3px));
      animation-timing-function: cubic-bezier(0.2, 0.7, 0.4, 1);
    }
    55% {
      transform: translateY(-11px) rotate(-6deg);
      animation-timing-function: cubic-bezier(0.5, 0, 0.8, 0.6);
    }
  }
  .under::before,
  .under .count,
  .under .line,
  .away::before,
  .away .call,
  .away .count,
  .away .line {
    opacity: 0;
  }
</style>
