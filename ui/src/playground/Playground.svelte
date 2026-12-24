<script lang="ts">
  import type { DeliveryOutcome } from '../inbox/protocol';
  import { browserHost } from '../overlay/host';
  import Perch from '../overlay/Perch.svelte';
  import { chirp } from '../overlay/sound';
  import { MockAgent } from './mockAgent';
  import { scenarios } from './scenarios';

  const agent = new MockAgent();
  const host = browserHost();
  let theme = $state<'light' | 'dark'>('light');
  let look = $state<'bird' | 'dot'>('bird');
  let speed = $state(1);
  let volume = $state(0.5);
  let second = $state(true);
  let delay = $state(0);
  let outcome = $state<DeliveryOutcome>('delivered');
  let log = $state<string[]>([]);
  let focus = $state('なし');
  let jumped = $state('');
  let editor: HTMLTextAreaElement;

  agent.onlog = (line) => (log = [line, ...log].slice(0, 5));
  agent.onjump = (session) => {
    jumped = `${session.project} のターミナル`;
    editor.focus();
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
    focus = active === editor ? 'エディター' : active?.closest('.perch') ? 'Perch' : 'なし';
  }
  const clock = new Date().toLocaleTimeString('ja-JP', { hour: '2-digit', minute: '2-digit' });
</script>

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
      <div class="buttons">
        <button onclick={() => agent.answerInTerminal()}>端末側で回答する</button>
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
      <label class="check"><input type="checkbox" bind:checked={second} />2つ目のモニター</label>
      <label>見た目
        <select bind:value={look}><option value="bird">鳥</option><option value="dot">ポッチ</option></select>
      </label>
      <label>テーマ
        <select bind:value={theme}><option value="light">ライト</option><option value="dark">ダーク</option></select>
      </label>
    </section>
  </aside>

  <main>
    <div class="window">
      <div class="title">notes.md<span>入力先: {focus}</span></div>
      <textarea
        bind:this={editor}
        spellcheck="false"
        aria-label="作業中のエディター"
        value={'ここは作業中のエディターの代わりです。\n文字を打ちながらイベントを流して、入力が奪われないか確かめてください。\n\n右下の帯にカーソルを乗せると一覧が開きます。\n'}
      ></textarea>
      <div class="log">
        <b>端末へ送られた返答</b>
        {#each log as line}<p>{line}</p>{:else}<p>まだありません</p>{/each}
      </div>
    </div>
    {#if second}
      <div class="second">
        <p>2つ目のモニター</p>
        <div class="taskbar">
          <div class="apps" aria-hidden="true">{#each { length: 3 } as _, index (index)}<i></i>{/each}</div>
          <div class="tray">
            <Perch link={agent} {host} {theme} {look} {speed} volume={0} quiet />
            <span aria-hidden="true">{clock}</span>
          </div>
        </div>
      </div>
    {/if}
    {#if jumped}<p class="jumped" role="status">{jumped}を前面に出しました</p>{/if}
  </main>

  <div class="taskbar">
    <div class="apps" aria-hidden="true">{#each { length: 5 } as _, index (index)}<i></i>{/each}</div>
    <div class="tray">
      <Perch link={agent} {host} {theme} {look} {speed} {volume} />
      <span aria-hidden="true">あ</span>
      <span aria-hidden="true">{clock}</span>
    </div>
  </div>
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
    grid-template: minmax(0, 1fr) 48px / 280px minmax(0, 1fr);
    height: 100dvh;
    color: var(--text);
    background: linear-gradient(#9fb9c6, #d5dfe0 70%, #e3dccf);
    font: 13px/1.6 'BIZ UDPGothic', sans-serif;
  }
  .desktop[data-theme='dark'] {
    --bar: #1a2226;
    --face: #20292e;
    --text: #e5ecee;
    --mute: #9fb0b7;
    --line: #3a484f;
    background: linear-gradient(#131d26, #2c3c47 75%, #4d4a4c);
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
    gap: 36px;
    min-width: 0;
    padding: 36px 48px;
  }
  /* transform があると、中の position: fixed がこの枠に収まる。 */
  .second {
    display: flex;
    flex: none;
    flex-direction: column;
    justify-content: space-between;
    width: 540px;
    border: 8px solid #20292e;
    border-radius: 10px;
    background: linear-gradient(#9fb9c6, #d5dfe0);
    transform: translateZ(0);
  }
  [data-theme='dark'] .second {
    background: linear-gradient(#131d26, #2c3c47);
  }
  .second p {
    margin: 0;
    padding: 10px 14px;
    color: var(--mute);
  }
  .second .taskbar {
    height: 48px;
  }
  .window {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    max-width: 860px;
    background: var(--face);
    border-radius: 8px;
    box-shadow: 0 10px 40px rgb(0 0 0 / 18%);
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
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    background: var(--bar);
    border-top: 1px solid var(--line);
  }
  .apps {
    flex: 1;
    display: flex;
    justify-content: center;
    gap: 14px;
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
      grid-template: 38dvh minmax(0, 1fr) 48px / minmax(0, 1fr);
    }
    main {
      padding: 12px;
    }
    .second {
      display: none;
    }
    .apps {
      display: none;
    }
    .tray {
      margin-left: auto;
    }
  }
</style>
