<script lang="ts">
  import { onMount } from 'svelte';
  import Bird from '../overlay/Bird.svelte';
  import { chirp } from '../overlay/sound';
  import '../overlay/tokens.css';
  import { addedLines, app, type Distribution, type HookChange, type Settings, type UpdateReport } from './app';

  let { first }: { first: Settings } = $props();
  // svelte-ignore state_referenced_locally
  let settings = $state(structuredClone(first));
  let distributions = $state<Distribution[]>();
  let installed = $state<Record<string, boolean>>({});
  let busy = $state('');
  let note = $state<Record<string, string>>({});
  let problem = $state('');
  let hooks = $state<Record<string, HookChange>>({});
  let opened = $state('');
  const callers = [
    ['antigravity', 'Antigravity', 'コマンドの承認は、登録しなくても届きます。ファイルなどの承認にも気づくには、~/.gemini/antigravity-cli/settings.json で "notifications": true にして、音を鳴らす必要があります。'],
    ['kiro', 'Kiro', 'Kiro CLI 3.4.0 以降が対象です。登録しないと、完了は届きません。'],
  ] as const;

  const dark = matchMedia('(prefers-color-scheme: dark)');
  let theme = $state(dark.matches ? 'dark' : 'light');
  dark.onchange = () => (theme = dark.matches ? 'dark' : 'light');

  async function save() {
    problem = '';
    try {
      await app.saveSettings($state.snapshot(settings));
    } catch (error) {
      problem = `設定を保存できませんでした。${error}`;
    }
  }
  async function look() {
    try {
      distributions = await app.distributions();
      // 止まっている WSL は、調べるだけで起動してしまうので触れない。
      await Promise.all(distributions.filter(({ running }) => running).map(({ name }) => check(name)));
    } catch (error) {
      distributions = [];
      problem = `WSL の一覧を取れませんでした。${error}`;
    }
  }
  async function check(name: string) {
    installed[name] = await app.isInstalled(name);
    if (installed[name]) await Promise.all(callers.map(([cli]) => readHooks(name, cli)));
  }
  async function readHooks(name: string, cli: string) {
    try {
      hooks[`${name}/${cli}`] = await app.hookChange(name, cli);
    } catch (error) {
      note[`${name}/${cli}`] = `設定ファイルを確かめられませんでした。${error}`;
    }
  }
  async function setHooks(name: string, cli: string, on: boolean) {
    const key = `${name}/${cli}`;
    busy = key;
    note[key] = '';
    try {
      await app.setHooks(name, cli, on);
      opened = '';
      note[key] = on ? '登録しました。次に起動した時から届きます。' : '登録を取り消しました。';
    } catch (error) {
      note[key] = `変更できませんでした。${error}`;
    }
    await readHooks(name, cli);
    busy = '';
  }
  async function change(name: string, action: 'install' | 'remove') {
    busy = name;
    note[name] = '';
    try {
      await app[action](name);
      installed[name] = action === 'install';
      if (installed[name]) await Promise.all(callers.map(([cli]) => readHooks(name, cli)));
      note[name] =
        action === 'install'
          ? '入れました。新しく開いたターミナルから、いつものコマンドで使えます。起動するとタスクバーの端に鳥がとまり、動いていない間は何も出ません。'
          : '取り除きました。シェルの設定も元に戻しています。';
    } catch (error) {
      // 一部だけ終わっていることがあるので、いまの状態を見直す。
      await check(name).catch(() => {});
      note[name] = `${action === 'install' ? '入れられませんでした' : '取り除けませんでした'}。${error}`;
    }
    busy = '';
  }
  void look();

  let update = $state.raw<UpdateReport>();
  const updateWords = $derived.by(() => {
    switch (update?.state) {
      case 'notFromStore':
        return 'Microsoft Store から入れたものではないので、ここからは更新できません。';
      case 'checking':
        return '確かめています…';
      case 'latest':
        return '最新の版です。';
      case 'found':
        return '新しい版があります。';
      case 'installing':
        return '新しい版を入れています…';
      case 'installed':
        return '新しい版を入れました。次に起動した時から使えます。';
      case 'failed':
        return `確かめられませんでした。しばらくしてから、もう一度試してください。（${update.reason}）`;
      default:
        return '';
    }
  });
  const checkedAt = $derived(
    update?.checkedAt
      ? new Date(update.checkedAt).toLocaleString('ja-JP', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })
      : undefined,
  );
  onMount(() => {
    const show = (id: string) => id && document.getElementById(id)?.scrollIntoView();
    const stops = [app.onUpdates((next) => (update = next)), app.onSection(show)];
    void app.updates().then((next) => {
      update ??= next;
      show(location.hash.slice(1));
    });
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  });
</script>

<main class="perch" data-theme={theme}>
  <section>
    <h1>WSL とつなぐ</h1>
    <p>
      WSL のホームに Perchlet を1つ置き、シェルの設定に1行足します。claude、agy、codex、kiro-cli
      を、いつもの名前のまま Perchlet が見守れるようになります。Codex は、次に起動した時に Hook の確認画面を出します。
      そこで Perchlet の分（perch hook）を認めると、完了も届きます。同じ名前の関数を自分で作っている CLI には、手を加えません。
    </p>
    {#each distributions ?? [] as { name, running } (name)}
      <div class="row">
        <div>
          <b>{name}</b>
          <span class="soft">{installed[name] ? 'つながっています' : running ? 'まだ入っていません' : '停止中'}</span>
        </div>
        {#if installed[name] || !running}
          <button class="link" disabled={busy !== ''} onclick={() => change(name, 'remove')}>取り除く</button>
        {/if}
        <button class={['act', { main: !installed[name] }]} disabled={busy !== ''} onclick={() => change(name, 'install')}>
          {busy === name ? '作業中…' : installed[name] ? '入れ直す' : '入れる'}
        </button>
        {#if note[name]}<p class="note" role="status">{note[name]}</p>{/if}
      </div>
      {#if installed[name]}
        {#each callers as [cli, label, need] (cli)}
          {const key = $derived(`${name}/${cli}`)}
          {const change = $derived(hooks[key])}
          {const on = $derived(change !== undefined && change.before === change.after)}
          <div class="row caller">
            <div>
              {label}
              <span class="soft">{on ? '質問と完了を知らせます' : '画面と音から分かる分だけ知らせます'}</span>
            </div>
            {#if on}
              <button class="link" disabled={busy !== ''} onclick={() => setHooks(name, cli, false)}>登録を取り消す</button>
            {:else if change}
              <button class="act" aria-expanded={opened === key} disabled={busy !== ''} onclick={() => (opened = opened === key ? '' : key)}>
                質問と完了も知らせる
              </button>
            {/if}
            <p class="need">{need}</p>
            {#if opened === key && change}
              <div class="review">
                <p>{change.before === null ? '次のファイルを作ります。' : '次のファイルに書き足します。元の内容は変えません。'}<br /><code>{change.path}</code></p>
                <pre>{addedLines(change).join('\n')}</pre>
                <button class="act main" disabled={busy !== ''} onclick={() => setHooks(name, cli, true)}>この内容で登録する</button>
              </div>
            {/if}
            {#if note[key]}<p class="note" role="status">{note[key]}</p>{/if}
          </div>
        {/each}
      {/if}
    {:else}
      <p class="soft">{distributions ? 'WSL が見つかりません。WSL を入れてから、この画面を開き直してください。' : '調べています…'}</p>
    {/each}
    <p class="need">
      Perchlet を Windows から削除する前に、「取り除く」を押してください。削除した後は、WSL で
      <code>~/.local/share/perch/perch remove</code> を実行すると元に戻ります。
    </p>
    <p class="need">サインインした時から動かすには、Windows の設定の「アプリ」→「スタートアップ」で Perchlet をオンにします。</p>
  </section>

  <section>
    <h1>見た目と音</h1>
    <div class="row looks" role="radiogroup" aria-label="エージェントの見た目">
      {#each [['bird', '鳥'], ['dot', 'ポッチ']] as const as [value, label] (value)}
        <label class={{ chosen: settings.look === value }}>
          <input type="radio" name="look" {value} bind:group={settings.look} onchange={save} />
          <Bird color="#2492a6" activity="working" look={value} wire />
          <Bird color="#d0708d" activity="waiting" look={value} wire />
          <span>{label}</span>
        </label>
      {/each}
    </div>
    <div class="row">
      <label class="volume">
        音量
        <input
          type="range" min="0" max="1" step="0.05"
          bind:value={settings.volume}
          onchange={() => {
            chirp('done', settings.volume);
            void save();
          }}
        />
        <output>{settings.volume === 0 ? '消音' : `${Math.round(settings.volume * 100)}%`}</output>
      </label>
    </div>
    <div class="row">
      <label class="switch">
        <input type="checkbox" bind:checked={settings.followScreen} onchange={save} />
        作業しているモニターに出す
      </label>
      <p class="need">ほかのモニターで窓を使い始めると、少し待ってから飛んで移ります。オフにすると、いつもメインのモニターに出します。Windows の設定で、すべてのモニターにタスクバーを出している必要があります。</p>
    </div>
  </section>

  <section>
    <h1>プロジェクトの名前</h1>
    <p>名前を付けないフォルダーは、フォルダー名で表示します。</p>
    {#each settings.projects as project, index (project)}
      <div class="row project">
        <input aria-label="フォルダー" placeholder="~/work/shop" bind:value={project.folder} onchange={save} />
        <input aria-label="表示する名前" placeholder="お店" bind:value={project.name} onchange={save} />
        <button
          class="link"
          onclick={() => {
            settings.projects.splice(index, 1);
            void save();
          }}>消す</button
        >
      </div>
    {/each}
    <button class="act" onclick={() => settings.projects.push({ folder: '', name: '' })}>名前を付ける</button>
  </section>
  <section id="update">
    <h1>更新</h1>
    <div class="row">
      <div>
        <b>{update?.current ?? ''}</b>
        <span class="soft" role="status">{updateWords}</span>
      </div>
      {#if update?.state === 'found'}
        <button class="act main" onclick={app.installUpdate}>更新して再起動</button>
      {:else if update && update.state !== 'notFromStore'}
        <button class="act" disabled={update.state === 'checking' || update.state === 'installing'} onclick={app.checkUpdates}>更新を確認</button>
      {/if}
      {#if update?.state === 'found'}<p class="need">押すと Perchlet は一度閉じて、開き直されます。戻らない時は、スタートメニューから開いてください。</p>{/if}
      {#if checkedAt}<p class="need">最後に確かめた時刻: {checkedAt}</p>{/if}
      {#if update?.state === 'found' && update.problem}<p class="note" role="alert">更新できませんでした。{update.problem}</p>{/if}
    </div>
    <div class="row">
      <label class="switch">
        <input type="checkbox" bind:checked={settings.autoCheck} onchange={save} />
        自動で確かめて、先に取っておく
      </label>
      <label class="every">
        確かめる間隔
        <select bind:value={settings.checkEvery} disabled={!settings.autoCheck} onchange={save}>
          <option value="sixHours">6時間ごと</option>
          <option value="day">毎日</option>
          <option value="week">毎週</option>
        </select>
      </label>
      <p class="need">新しい版があれば帯で知らせます。入れるのは、ここか右クリックのメニューの「更新して再起動」を押した時だけです。Store の自動更新を切っている時と、従量制の回線では、先に取らずに知らせます。切っていても、Microsoft Store の自動更新で新しくなることがあります。</p>
    </div>
  </section>
  {#if problem}<p class="note" role="alert">{problem}</p>{/if}
</main>

<style>
  :global(body) {
    margin: 0;
  }
  main {
    min-height: 100vh;
    padding: 24px 28px 32px;
    background: var(--sky-lift);
  }
  section + section {
    margin-top: 28px;
    padding-top: 22px;
    border-top: 1px solid var(--sky-sink);
  }
  h1 {
    margin: 0 0 4px;
    font-size: 15px;
  }
  p {
    margin: 0 0 12px;
    max-width: 62ch;
    color: var(--ink-soft);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
    padding: 8px 0;
  }
  .row > div {
    flex: 1;
  }
  .soft {
    margin-left: 10px;
    color: var(--ink-soft);
  }
  .note {
    flex-basis: 100%;
    margin: 0;
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .need {
    flex-basis: 100%;
    margin: 0;
    font-size: 12px;
  }
  .need + .need {
    margin-top: 6px;
  }
  .switch,
  .every {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .switch {
    flex: 1;
  }
  .switch input {
    accent-color: var(--ink);
  }
  select {
    padding: 5px 8px;
    font: inherit;
    color: inherit;
    background: var(--sky);
    border: 1px solid var(--wire);
    border-radius: 7px;
  }
  select:disabled {
    opacity: 0.45;
  }
  .caller {
    padding: 4px 0 4px 16px;
  }
  .row > .review {
    flex-basis: 100%;
  }
  .review p {
    margin: 4px 0 8px;
  }
  .review pre {
    max-height: 220px;
    margin: 0 0 10px;
    padding: 10px 12px;
    overflow: auto;
    font-size: 12px;
    background: var(--sky);
    border-radius: 6px;
  }
  .looks label {
    display: flex;
    align-items: end;
    gap: 6px;
    padding: 12px 16px 10px;
    border-radius: 8px;
    background: var(--sky);
    cursor: pointer;
  }
  .looks span {
    margin-left: 8px;
  }
  .looks .chosen {
    box-shadow: inset 0 0 0 2px var(--ink);
  }
  .looks input {
    position: absolute;
    opacity: 0;
  }
  .looks label:focus-within {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .volume {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 14px;
  }
  .volume input {
    flex: 1;
    accent-color: var(--ink);
  }
  output {
    min-width: 4ch;
    text-align: right;
  }
  .project input {
    flex: 1;
    min-width: 120px;
    height: 34px;
    padding: 0 10px;
    font: inherit;
    color: inherit;
    background: var(--sky);
    border: 1px solid var(--wire);
    border-radius: 6px;
  }
</style>
