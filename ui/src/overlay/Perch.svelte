<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { flip } from 'svelte/animate';
  import { prefersReducedMotion } from 'svelte/motion';
  import { slide } from 'svelte/transition';
  import {
    disconnected, emptyInbox, inOrder, isSettled, pendingItems, receive, replySent, type Inbox,
  } from '../inbox/inbox';
  import type { Answer, Item } from '../inbox/protocol';
  import Band from './Band.svelte';
  import { emptyDraft, isStarted, type Draft } from './drafts';
  import { provideHost, type Host } from './host';
  import type { Link } from './link';
  import { ARRIVE, LEAVE, unfurl } from './motion';
  import Peek from './Peek.svelte';
  import Row from './Row.svelte';
  import { seatFor, type Seat } from './seat';
  import { trackShape } from './shape';
  import { chirp } from './sound';
  import './tokens.css';
  import { announcement, plumageFor, twinHint } from './wording';

  interface Props {
    link: Link;
    host: Host;
    theme?: 'light' | 'dark';
    look?: 'bird' | 'dot';
    speed?: number;
    volume?: number;
    /** タスクバーの上でなく、ほかの窓の上に浮かんでいるか。 */
    floating?: boolean;
    /** 下に敷くタスクバーの高さ。 */
    bar?: number;
    /** 帯の右端から隣のアイコンまでの幅。読めなければ null。 */
    room?: number | null;
    /** ほかのモニターへ飛び立っているか。 */
    away?: boolean;
    /** 全画面などで、帯ごと見えないか。 */
    hidden?: boolean;
  }
  let { link, host, theme = 'light', look = 'bird', speed: chosenSpeed = 1, volume = 0.5, floating = false, bar = 48, room = null, away = false, hidden = false }: Props = $props();
  // svelte-ignore state_referenced_locally
  provideHost(host);
  const speed = $derived(prefersReducedMotion.current ? 0 : chosenSpeed);

  const OPEN_DELAY = 130;
  const CLOSE_DELAY = 380;
  const ANNOUNCE_FOR = 3200;
  /** WSL 側は届くとすぐに項目を消すので、何と答えたかを読める間だけ残す。 */
  const SHOW_DELIVERED = 1400;
  /** 引っ込めている時に知らせた後、縮んで元の所へ戻るのを待ってからもぐる。 */
  const DIVE_AFTER = 520;

  let inbox = $state.raw<Inbox>(emptyInbox);
  let listOpen = $state(false);
  let pinned = $state(false);
  /** null は利用者が閉じた状態、undefined はまだ触っていない状態。 */
  let openItem = $state<string | null>();
  let peekItem = $state<string>();
  let drafts = $state<Record<string, Draft>>({});
  let label = $state('');
  let unreachable = $state.raw<Record<string, string>>({});
  let now = $state(Date.now());
  let width = $state(0);
  let hovered = $state(false);
  /** 利用者が引っ込めているか。知らせる間と一覧を開いている間だけ、出てくる。 */
  let tucked = $state(false);
  let under = $state(false);
  let seat = $state<Seat>('bar');
  let root: HTMLElement;
  let hoverTimer: ReturnType<typeof setTimeout> | undefined;
  let labelTimer: ReturnType<typeof setTimeout> | undefined;
  let arrivals: Item[] = [];
  /** 見えない間に届いた分。見えるようになってから知らせる。 */
  let missed: Item[] = [];

  const rows = $derived(
    inOrder(inbox.items).flatMap((item) => {
      const session = sessionOf(item);
      return session ? [{ item, session }] : [];
    }),
  );
  const openId = $derived.by(() => {
    if (openItem === null || rows.some(({ item }) => item.id === openItem)) return openItem;
    return rows.length === 1 ? rows[0]!.item.id : undefined;
  });
  const colors = $derived(plumageFor(inbox.sessions.map((session) => session.project)));
  const pendingCount = $derived(pendingItems(inbox).length);
  const peeking = $derived(inbox.items.find((item) => item.id === peekItem && !isSettled(inbox, item)));
  /** 一覧にだけ出る案内がある間は、鳥がいなくても帯を出しておく。 */
  const troubled = $derived(inbox.connection === 'incompatible' || Object.keys(unreachable).length > 0);
  const sessionOf = (item: Item) => inbox.sessions.find((session) => session.id === item.sessionId);

  onMount(() => {
    const stop = link.listen({
      message(message) {
        if (message.type === 'itemRemoved' && inbox.deliveries[message.itemId]?.state === 'delivered') {
          setTimeout(() => (inbox = receive(inbox, message)), SHOW_DELIVERED);
          return;
        }
        const known = new Set(inbox.items.map((item) => item.id));
        const changed = message.type === 'snapshot' ? message.items : message.type === 'itemChanged' ? [message.item] : [];
        inbox = receive(inbox, message);
        // 切れている間に届いた分は、つなぎ直した時にまとめて1回だけ知らせる。
        const added = inOrder(changed.filter((item) => !known.has(item.id) && !item.resolvedInTerminal));
        if (added.length > 0 && inbox.connection !== 'incompatible') announce(added);
        if (message.type === 'delivery' && message.outcome !== 'delivered') failed(message);
      },
      unreachable: (reasons) => (unreachable = reasons),
      lost: () => (inbox = disconnected(inbox)),
    });
    const stopTracking = trackShape(root, host.shape);
    const stopOutside = host.onClickOutside(clickOutside);
    const stopSaying = host.onSay((words) => {
      if (!listOpen && !peekItem) say(words);
    });
    const stopTucking = host.onTuck(() => (tucked ? recall() : tuck()));
    const clock = setInterval(() => (now = Date.now()), 20_000);
    return () => {
      stop();
      stopTracking();
      stopOutside();
      stopSaying();
      stopTucking();
      clearInterval(clock);
      clearTimeout(hoverTimer);
      clearTimeout(labelTimer);
    };
  });

  $effect(() => {
    const ids = new Set(inbox.items.map((item) => item.id));
    untrack(() => {
      for (const id of Object.keys(drafts)) if (!ids.has(id)) delete drafts[id];
    });
  });
  $effect(() => {
    if (peekItem && !peeking) peekItem = undefined;
  });

  // 使っている間に足元が動くと、押し間違える。
  $effect(() => {
    if (hovered || listOpen || peekItem) return;
    seat = floating ? 'bar' : seatFor(room, width);
  });

  /** 鳥も知らせもない間は、帯ごと出さない。最後の1羽が飛び去るまでは残す。 */
  let vacant = $state(true);
  $effect.pre(() => {
    if (inbox.sessions.length > 0 || troubled || label || listOpen || peekItem) {
      vacant = false;
      return;
    }
    const timer = setTimeout(() => (vacant = true), LEAVE * speed);
    return () => clearTimeout(timer);
  });

  let wasVacant = true;
  $effect(() => {
    const fresh = wasVacant;
    wasVacant = vacant;
    if (!tucked || vacant || label || listOpen || peekItem) {
      under = false;
      return;
    }
    // 1羽目は、とまるところを見せてからもぐる。
    const timer = setTimeout(() => (under = true), (DIVE_AFTER + (fresh ? ARRIVE : 0)) * speed);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    if (hidden) return;
    untrack(() => {
      const left = missed.filter(({ id }) => pendingItems(inbox).some((item) => item.id === id));
      missed = [];
      if (left.some(({ id }) => inbox.deliveries[id])) warn();
      else if (left.length > 0) show(left);
    });
  });

  // 書きかけは残るので、移った先で続きを書ける。
  $effect(() => {
    if (away) untrack(() => listOpen && !peekItem && closeList());
  });

  /** 最後の1件が片付いたら、空の一覧を残さない。何もない時に利用者が開いた一覧は、そのままにする。 */
  let hadRows = false;
  $effect(() => {
    const has = rows.length > 0;
    const emptied = hadRows && !has && inbox.connection === 'connected';
    hadRows = has;
    if (emptied) untrack(() => listOpen && closeList());
  });

  function announce(items: Item[]) {
    now = Date.now();
    chirp(items[0]!.kind, volume);
    if (listOpen || peekItem) return;
    if (hidden) missed = [...missed, ...items];
    else show(items);
  }
  function show(items: Item[]) {
    arrivals = label ? [...arrivals, ...items] : items;
    say(announcement(arrivals, (entry) => sessionOf(entry)?.project ?? ''));
  }
  function say(text: string) {
    label = text;
    clearTimeout(labelTimer);
    labelTimer = setTimeout(() => (label = ''), ANNOUNCE_FOR);
  }
  /** 一覧を閉じた後に返答の失敗が分かっても、気づけるようにする。 */
  function failed({ itemId, replyId }: { itemId: string; replyId: string }) {
    if (inbox.deliveries[itemId]?.replyId !== replyId || listOpen || peekItem) return;
    openItem = itemId;
    chirp('error', volume);
    if (hidden) missed = [...missed, ...inbox.items.filter(({ id }) => id === itemId)];
    else warn();
  }
  function warn() {
    arrivals = [];
    say('返答を確かめてください');
  }

  function openList() {
    clearTimeout(hoverTimer);
    // 開いた瞬間に帯が縮むとカーソルが外れて閉じるため、名前は一覧を閉じるまで残す。
    clearTimeout(labelTimer);
    now = Date.now();
    listOpen = true;
  }
  function closeList() {
    clearTimeout(hoverTimer);
    listOpen = false;
    pinned = false;
    label = '';
    openItem ??= undefined;
    host.returnFocus();
  }
  function tuck() {
    clearTimeout(labelTimer);
    peekItem = undefined;
    closeList();
    tucked = true;
    under = true;
    host.tucked(true);
  }
  function recall() {
    tucked = false;
    host.tucked(false);
  }
  const writing = () => root.contains(document.activeElement) && document.activeElement instanceof HTMLTextAreaElement;

  const isSent = (id: string) => ['sending', 'delivered'].includes(inbox.deliveries[id]?.state ?? '');
  function enter() {
    hovered = true;
    clearTimeout(hoverTimer);
    if (!listOpen && !under) hoverTimer = setTimeout(openList, OPEN_DELAY);
  }
  function leave() {
    hovered = false;
    clearTimeout(hoverTimer);
    hoverTimer = setTimeout(() => {
      // 答えると一覧が縮んでカーソルが外れる。何と答えたかを読める間は待つ。
      if (inbox.items.some(({ id }) => isSent(id))) leave();
      else if (listOpen && !pinned && !peekItem && !writing()) closeList();
    }, CLOSE_DELAY);
  }
  function openMenu() {
    clearTimeout(hoverTimer);
    if (listOpen && !writing()) closeList();
    host.openMenu();
  }
  function clickBand() {
    if (under) recall();
    else if (listOpen && pinned) closeList();
    else {
      openList();
      pinned = true;
    }
  }

  /** 入力欄を使う時だけフォーカスを受け取り、それ以外の操作では作業中の窓から奪わない。 */
  function keepFocus(event: MouseEvent) {
    if ((event.target as Element).closest('textarea, .peek')) host.takeFocus();
    else event.preventDefault();
  }

  function answer(item: Item, content: Answer) {
    const replyId = crypto.randomUUID();
    inbox = replySent(inbox, replyId, item.id, content);
    void link.send({ type: 'reply', replyId, itemId: item.id, answer: content });
    // 項目が減って一覧が縮んでも、残りを続けて処理できるようにする。
    if (pendingCount > 1) pinned = true;
    if (content.type === 'key') return;
    const peeked = peekItem !== undefined;
    peekItem = undefined;
    // カーソルは一覧の外にあるので、残りがなければここで閉じる。
    if (peeked && pendingCount <= 1) closeList();
    else host.returnFocus();
  }
  async function jump(item: Item) {
    peekItem = undefined;
    closeList();
    if (!(await link.send({ type: 'jump', sessionId: item.sessionId }))) say('窓が見つかりません');
  }
  function closePeek() {
    peekItem = undefined;
    listOpen = true;
    pinned = true;
    host.returnFocus();
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.isComposing) return;
    if (peekItem) closePeek();
    else if (listOpen) closeList();
    else return;
    event.preventDefault();
  }
  function clickOutside() {
    if (!listOpen || peekItem) return;
    // 送った答えの印は、書きかけではない。
    if (!Object.entries(drafts).some(([id, draft]) => !isSent(id) && isStarted(draft))) closeList();
    else pinned = false;
  }
</script>

<svelte:window {onkeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="perch"
  data-theme={theme}
  style:--t={speed}
  bind:this={root}
  onmousedown={keepFocus}
>
  {#if peeking && sessionOf(peeking)}
    <div class={['stage', seat]}>
      <Peek
        {inbox} {speed} {look}
        item={peeking}
        session={sessionOf(peeking)!}
        color={colors[sessionOf(peeking)!.project]!}
        bind:draft={() => drafts[peeking.id] ?? emptyDraft, (draft) => (drafts[peeking.id] = draft)}
        onanswer={(content) => answer(peeking, content)}
        onclose={closePeek}
        onjump={() => jump(peeking)}
      />
    </div>
  {/if}

  <div class={['dock', seat]} style:--bar="{bar}px" onpointerenter={enter} onpointerleave={leave}>
    {#if listOpen && !peekItem}
      <section class="list" aria-label="未処理の一覧" transition:unfurl={{ duration: 240 * speed }}>
        {#if inbox.connection === 'lost'}
          <p class="banner" role="status">WSL との接続が切れました。つなぎ直しています。書きかけの返答は残ります。</p>
        {:else if inbox.connection === 'incompatible'}
          <p class="banner" role="status">WSL 側の Perchlet と版が合いません。Perchlet を更新してください。</p>
        {/if}
        {#each Object.entries(unreachable) as [name, reason] (name)}
          <p class="banner" role="status">{name} につなげません。設定の「入れ直す」を試してください。（{reason}）</p>
        {/each}
        {#each rows as { item, session } (item.id)}
          <div animate:flip={{ duration: 260 * speed }} out:slide|local={{ duration: 220 * speed }}>
              <Row
                {inbox} {item} {session} hint={twinHint(session, inbox.sessions)} color={colors[session.project]!} {now} {speed} {look}
                open={openId === item.id}
                bind:draft={() => drafts[item.id] ?? emptyDraft, (draft) => (drafts[item.id] = draft)}
                ontoggle={() => {
                  pinned = true;
                  openItem = openId === item.id ? null : item.id;
                }}
                onanswer={(content) => answer(item, content)}
                onpeek={() => {
                  host.takeFocus();
                  peekItem = item.id;
                }}
                onjump={() => jump(item)}
                ondismiss={() => link.send({ type: 'dismiss', itemId: item.id })}
              />
          </div>
        {/each}
        <!-- つながらない間は、起動しても現れない。 -->
        {#if rows.length === 0 && (inbox.sessions.length > 0 || !troubled)}
          <p class="quiet">
            {inbox.sessions.length > 0
              ? `${inbox.sessions.length}つのエージェントが作業中です。届いた質問や完了はここに溜まります。`
              : 'WSL のターミナルで claude や agy を起動すると、ここに現れます。'}
          </p>
        {/if}
      </section>
    {/if}
    <Band {floating} {seat} {away} {under} {vacant} {troubled} ontuck={tuck} bind:width {inbox} {colors} {label} {speed} {look} expanded={listOpen} onclick={clickBand} onmenu={openMenu} />
  </div>
  <span class="live" role="status">{label}</span>
  <span class="live">未処理 {pendingCount}</span>
</div>

<style>
  .dock {
    /* 帯の下端から、足元の線の上端まで。 */
    --foot: 7.9px;
    --rise: max(0px, (var(--bar) - 40px) / 2);
    position: relative;
    display: flex;
    margin-bottom: var(--rise);
    transition: margin calc(var(--t) * 460ms) var(--settle);
  }
  /* 帯の足元の線を、タスクバーの上端に重ねる。 */
  .dock.edge {
    --rise: calc(var(--bar) - var(--foot));
  }
  .list {
    position: absolute;
    right: 0;
    bottom: calc(100% + 10px);
    width: min(420px, calc(100vw - 24px));
    max-height: min(640px, calc(100vh - 90px));
    padding: 8px 0;
    overflow: hidden auto;
    overscroll-behavior: contain;
    background: var(--sky);
    border-radius: 12px;
    box-shadow: var(--shade);
  }
  /* 帯と一覧のすき間を通る間に閉じないようにする。 */
  .dock:has(.list)::before {
    content: '';
    position: absolute;
    right: 0;
    bottom: 100%;
    width: min(420px, calc(100vw - 24px));
    height: 12px;
  }
  @media (max-width: 760px) {
    .list {
      position: fixed;
      right: 12px;
      bottom: calc(var(--rise) + 50px);
    }
  }
  .banner {
    margin: 0 8px 8px;
    padding: 9px 12px;
    background: var(--call-wash);
    border-radius: 6px;
  }
  .quiet {
    margin: 0;
    padding: 14px 18px;
    color: var(--ink-soft);
  }
  .stage {
    position: fixed;
    inset: 24px 0 64px;
    z-index: 2;
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
  }
  /* 縁にとまっている鳥に重ねない。 */
  .stage.edge {
    bottom: 84px;
  }
  .stage > :global(*) {
    pointer-events: auto;
  }
  .live {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
