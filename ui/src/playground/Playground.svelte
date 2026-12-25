<script lang="ts">
  import { onMount } from 'svelte';
  import type { DeliveryOutcome } from '../inbox/protocol';
  import { browserHost } from '../overlay/host';
  import Perch from '../overlay/Perch.svelte';
  import { chirp } from '../overlay/sound';
  import { MockAgent } from './mockAgent';
  import { scenarios } from './scenarios';

  const agent = new MockAgent();
  let hidden = $state(false);
  let menuOpen = $state(false);
  let toggleTuck = () => {};
  /** 右クリックのメニューは、本物では Windows のものになる。 */
  const host = {
    ...browserHost(),
    openMenu: () => (menuOpen = true),
    onTuck(handler: () => void) {
      toggleTuck = handler;
      return () => {};
    },
    tucked: (on: boolean) => (hidden = on),
  };
  let theme = $state<'light' | 'dark'>('light');
  let look = $state<'bird' | 'dot'>('bird');
  let speed = $state(1);
  let volume = $state(0.5);
  /** 画面ごとの、タスクバーに並ぶアプリの数。 */
  let apps = $state([6, 5]);
  let delay = $state(0);
  let outcome = $state<DeliveryOutcome>('delivered');
  let log = $state<string[]>([]);
  let focus = $state('なし');
  let jumped = $state('');
  let screens: HTMLElement;
  let editors = $state<HTMLTextAreaElement[]>([]);
  let working = 0;
  let shown = $state(0);
  let away = $state(false);
  let place = $state({ right: 0, bottom: 0, room: null as number | null });
  let settling: ReturnType<typeof setTimeout> | undefined;
  /** 作業する画面が変わってから移るまでの間と、飛び立つのにかける時間。 */
  const SETTLE = 500;
  const TAKE_OFF = 260;

  agent.onlog = (line) => (log = [line, ...log].slice(0, 5));
  agent.onjump = (session) => {
    jumped = `${session.project} のターミナル`;
    editors[working]?.focus();
    setTimeout(() => (jumped = ''), 1800);
  };
  $effect(() => {
    agent.outcome = outcome;
  });

  function after(action: () => void) {
    if (delay === 0) action();
    else setTimeout(action, delay * 1000);
  }
  function burst() {
    [0, 3, 5].forEach((index, order) => setTimeout(() => agent.play(scenarios[index]!), order * 260));
  }
  function trackFocus() {
    const active = document.activeElement;
    focus = active instanceof HTMLTextAreaElement && editors.includes(active) ? 'エディター' : active?.closest('.perch') ? 'Perch' : 'なし';
  }
  function measure() {
    const all = screens.getBoundingClientRect();
    const bar = screens.querySelectorAll('.taskbar')[shown]!;
    const tray = bar.querySelector('.tray')!.getBoundingClientRect();
    const last = bar.querySelector('.apps')!.lastElementChild?.getBoundingClientRect();
    const right = tray.left - 6;
    place = { right: all.right - right, bottom: all.bottom - bar.getBoundingClientRect().bottom, room: right - (last?.right ?? 0) };
  }
  function work(index: number) {
    working = index;
    clearTimeout(settling);
    settling = setTimeout(follow, SETTLE);
  }
  /** 本物では Windows 側が受け持つ。使っている間は移らない。 */
  function follow() {
    if (working === shown) return;
    if (screens.querySelector('.perch .peek, .perch .dock:hover')) {
      settling = setTimeout(follow, SETTLE);
      return;
    }
    away = true;
    setTimeout(() => {
      shown = working;
      measure();
      requestAnimationFrame(() => (away = false));
    }, TAKE_OFF * speed);
  }
  $effect(() => {
    void apps[0];
    void apps[1];
    measure();
  });
  onMount(() => {
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  });
  const clock = new Date().toLocaleTimeString('ja-JP', { hour: '2-digit', minute: '2-digit' });
</script>

<svelte:window onpointerdown={({ target }) => !(target as Element).closest('.menu') && (menuOpen = false)} />
<svelte:document onfocusin={trackFocus} onfocusout={() => setTimeout(trackFocus)} />

<div class="desktop" data-theme={theme}>
  <aside>
    <h1>Perch プレイグラウンド</h1>
    <section>
      <h2>イベントを流す</h2>
      <div class="buttons">
        {#each scenarios as scenario (scenario.label)}
          <button onclick={() => after(() => agent.play(scenario))}>{scenario.label}</button>
        {/each}
        <button onclick={() => after(burst)}>3件続けて</button>
      </div>
      <label>流すまでの待ち <output>{delay}秒</output><input type="range" min="0" max="5" bind:value={delay} /></label>
    </section>
    <section>
      <h2>画面</h2>
      <p class="hint">窓をクリックすると、その画面で作業していることになります。</p>
      <label>左の画面のアプリの数 <output>{apps[0]}</output><input type="range" min="0" max="12" bind:value={apps[0]} /></label>
      <label>右の画面のアプリの数 <output>{apps[1]}</output><input type="range" min="0" max="12" bind:value={apps[1]} /></label>
    </section>
    <section>
      <h2>状態</h2>
      <label>返答の届き方
        <select bind:value={outcome}>
          <option value="delivered">届く</option>
          <option value="unconfirmed">届いたか未確認</option>
          <option value="draftInTerminal">端末に書きかけがある</option>
          <option value="notWritten">今は書き込めない</option>
        </select>
      </label>
      <label class="check"><input type="checkbox" checked onchange={(event) => agent.setOnline(event.currentTarget.checked)} />WSL と接続中</label>
      <label class="check"><input type="checkbox" onchange={(event) => agent.setReachable(!event.currentTarget.checked)} />WSL につなげない案内を出す</label>
      <div class="buttons">
        <button onclick={() => agent.answerInTerminal()}>端末側で回答する</button>
        <button onclick={() => agent.startOne()}>CLI を1つ起動</button>
        <button onclick={() => agent.endOne()}>CLI を1つ終了</button>
        <button onclick={() => agent.endAll()}>全 CLI を終了</button>
        <button onclick={() => agent.reset()}>最初に戻す</button>
      </div>
    </section>
    <section>
      <h2>手触り</h2>
      <label>動きの長さ <output>{speed.toFixed(1)}倍</output><input type="range" min="0.4" max="3" step="0.1" bind:value={speed} /></label>
      <label>音量 <output>{Math.round(volume * 100)}%</output><input type="range" min="0" max="1" step="0.05" bind:value={volume} /></label>
      <div class="buttons">
        <button onclick={() => chirp('question', volume)}>質問の音</button>
        <button onclick={() => chirp('done', volume)}>完了の音</button>
        <button onclick={() => chirp('error', volume)}>エラーの音</button>
      </div>
      <label>見た目
        <select bind:value={look}><option value="bird">鳥</option><option value="dot">ポッチ</option></select>
      </label>
      <label>テーマ
        <select bind:value={theme}><option value="light">ライト</option><option value="dark">ダーク</option></select>
      </label>
    </section>
  </aside>

  <main bind:this={screens}>
    {#each ['ノート PC（メイン）', '外付けモニター'] as name, index (name)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="screen" onpointerdown={() => work(index)}>
        <div class="window">
          <div class="title">{name}<span>{index === 0 ? `入力先: ${focus}` : ''}</span></div>
          <textarea
            bind:this={editors[index]}
            spellcheck="false"
            aria-label="{name}のエディター"
            value={index === 0
              ? 'ここは作業中のエディターの代わりです。\n文字を打ちながらイベントを流して、入力が奪われないか確かめてください。\n\n右下の鳥にカーソルを乗せると一覧が開きます。\n鳥をつまんで下へ払うか、右クリックすると引っ込みます。のぞいている頭を押すと戻ります。\n'
              : 'こちらをクリックすると、0.5秒ほどで鳥が移ってきます。\n'}
          ></textarea>
          {#if index === 0}
            <div class="log">
              <b>端末へ送られた返答</b>
              {#each log as line}<p>{line}</p>{:else}<p>まだありません</p>{/each}
            </div>
          {/if}
        </div>
        <div class="taskbar">
          <div class="apps" aria-hidden="true">{#each { length: apps[index]! } as _, app (app)}<i></i>{/each}</div>
          <div class="tray">
            <span aria-hidden="true">∧</span>
            <span aria-hidden="true">あ</span>
            <span aria-hidden="true">{clock}</span>
          </div>
        </div>
      </div>
    {/each}
    <div class="slot" style:right="{place.right}px" style:bottom="{place.bottom}px">
      {#if menuOpen}
        <div class="menu">
          <button disabled>設定</button>
          <button disabled>更新を確認</button>
          <button onclick={() => ((menuOpen = false), toggleTuck())}>{hidden ? '鳥を呼び戻す' : '鳥を引っ込める'}</button>
          <button disabled>Perchlet を終了</button>
        </div>
      {/if}
      <Perch link={agent} {host} {theme} {look} {speed} {volume} {away} room={place.room} bar={48} />
    </div>
    {#if jumped}<p class="jumped" role="status">{jumped}を前面に出しました</p>{/if}
  </main>
</div>

<style>
  :global(body) {
    margin: 0;
  }
  .desktop {
    --bar: #e4eaee;
    --face: #f8fafb;
    --text: #1b2529;
    --mute: #5a6a72;
    --line: #c8d2d7;
    display: grid;
    grid-template: minmax(0, 1fr) / 280px minmax(0, 1fr);
    height: 100dvh;
    color: var(--text);
    background: #20292e;
    font: 13px/1.6 'BIZ UDPGothic', sans-serif;
  }
  .desktop[data-theme='dark'] {
    --bar: #1a2226;
    --face: #20292e;
    --text: #e5ecee;
    --mute: #9fb0b7;
    --line: #3a484f;
    background: #0b1013;
  }
  aside {
    padding: 16px;
    overflow: auto;
    background: var(--face);
    border-right: 1px solid var(--line);
  }
  h1 {
    margin: 0 0 12px;
    font-size: 15px;
  }
  h2 {
    margin: 18px 0 8px;
    font-size: 12px;
    color: var(--mute);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 10px;
  }
  aside button,
  select {
    padding: 4px 9px;
    font: inherit;
    color: inherit;
    background: transparent;
    border: 1px solid var(--line);
    border-radius: 5px;
  }
  aside button:hover {
    border-color: var(--text);
  }
  select option {
    color: #1b2529;
  }
  label {
    display: block;
    margin-bottom: 8px;
  }
  output {
    float: right;
    color: var(--mute);
  }
  select {
    float: right;
  }
  input[type='range'] {
    display: block;
    width: 100%;
    accent-color: var(--text);
  }
  .check input {
    margin: 0 8px 0 0;
    accent-color: var(--text);
  }
  main {
    position: relative;
    display: flex;
    gap: 14px;
    min-width: 0;
    padding: 14px;
  }
  .screen {
    display: flex;
    flex-direction: column;
    min-width: 0;
    border-radius: 6px;
    overflow: hidden;
    background: linear-gradient(#9fb9c6, #d5dfe0);
  }
  .screen:first-child {
    flex: 5;
    align-self: flex-end;
    height: 78%;
  }
  .screen:nth-child(2) {
    flex: 6;
  }
  [data-theme='dark'] .screen {
    background: linear-gradient(#131d26, #2c3c47);
  }
  .slot {
    position: absolute;
    display: flex;
    align-items: flex-end;
  }
  .menu {
    position: absolute;
    right: 0;
    bottom: 54px;
    z-index: 3;
    display: grid;
    width: 170px;
    padding: 4px;
    background: var(--face);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: 0 8px 24px rgb(0 0 0 / 25%);
  }
  .menu button {
    padding: 6px 12px;
    font: inherit;
    color: inherit;
    text-align: left;
    background: none;
    border: 0;
    border-radius: 5px;
  }
  .menu button:not(:disabled):hover {
    background: var(--bar);
  }
  .menu button:disabled {
    opacity: 0.45;
  }
  .hint {
    margin: 0 0 8px;
    color: var(--mute);
  }
  .window {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
    background: var(--face);
    overflow: hidden;
  }
  .title {
    display: flex;
    justify-content: space-between;
    padding: 7px 14px;
    color: var(--mute);
    border-bottom: 1px solid var(--line);
  }
  .window textarea {
    flex: 1;
    padding: 16px 18px;
    resize: none;
    font: 14px/1.9 'BIZ UDGothic', monospace;
    color: inherit;
    background: none;
    border: 0;
    outline: 0;
  }
  .log {
    min-height: 120px;
    padding: 10px 18px 14px;
    border-top: 1px solid var(--line);
  }
  .log p {
    margin: 2px 0 0;
    color: var(--mute);
    white-space: pre-wrap;
  }
  .jumped {
    position: absolute;
    top: 48px;
    left: 50%;
    margin: 0;
    padding: 8px 16px;
    color: var(--face);
    background: var(--text);
    border-radius: 6px;
  }
  .taskbar {
    flex: none;
    height: 48px;
    display: flex;
    align-items: center;
    background: var(--bar);
    border-top: 1px solid var(--line);
  }
  .apps {
    flex: 1;
    display: flex;
    justify-content: center;
    gap: 18px;
  }
  .apps i {
    width: 24px;
    height: 24px;
    background: var(--line);
    border-radius: 5px;
  }
  .tray {
    display: flex;
    align-items: center;
    gap: 14px;
    padding-right: 14px;
  }
  @media (max-width: 760px) {
    .desktop {
      grid-template: 38dvh minmax(0, 1fr) / minmax(0, 1fr);
    }
    .screen:first-child {
      display: none;
    }
  }
</style>
