<script lang="ts">
  import { canReply, type Inbox } from '../inbox/inbox';
  import type { Answer, Item, Session } from '../inbox/protocol';
  import Bird from './Bird.svelte';
  import BodyView from './BodyView.svelte';
  import Command from './Command.svelte';
  import type { Draft } from './drafts';
  import { lift } from './motion';
  import ReplyForm from './ReplyForm.svelte';
  import { cliName, deliveryNote, kindLabel } from './wording';

  interface Props {
    inbox: Inbox;
    item: Item;
    session: Session;
    color: string;
    speed: number;
    look: 'bird' | 'dot';
    draft: Draft;
    onanswer: (answer: Answer) => void;
    onclose: () => void;
    onjump: () => void;
  }
  let { inbox, item, session, color, speed, look, draft = $bindable(), onanswer, onclose, onjump }: Props = $props();
  const delivery = $derived(inbox.deliveries[item.id]?.state);
  let sheet: HTMLElement;
  $effect(() => sheet.focus());
</script>

<div
  class="peek"
  role="dialog"
  aria-label="{session.project} {kindLabel[item.kind]}"
  tabindex="-1"
  bind:this={sheet}
  transition:lift={{ duration: 300 * speed }}
>
  <header>
    <Bird {color} wire activity={item.kind === 'done' ? 'idle' : item.kind === 'error' ? 'failed' : 'waiting'} {look} />
    <h1>{session.project}<span>{cliName[session.cli]} の{kindLabel[item.kind]}</span></h1>
    <button class="act" onclick={onjump}>ターミナルへ移動</button>
    <button class="close" aria-label="閉じて一覧へ戻る" title="閉じて一覧へ戻る（Esc）" onclick={onclose}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="m3 3 10 10M13 3 3 13" /></svg>
    </button>
  </header>
  <div class="text">
    <div class="measure">{#if item.body}<BodyView body={item.body} />{/if}</div>
  </div>
  <footer>
    {#if inbox.connection === 'lost'}<p role="status">WSL との接続が切れています。戻るまで送信できません。</p>
    {:else if deliveryNote(delivery, session.cli, item.kind)}<p role="status">{deliveryNote(delivery, session.cli, item.kind)}</p>{/if}
    {#if item.kind === 'approval'}<div class="command"><Command tool={item.tool} command={item.command} /></div>{/if}
    {#if item.replyable}<ReplyForm {item} bind:draft enabled={canReply(inbox, item)} {speed} {look} showQuestion {onanswer} />
    {:else}<p>この項目は端末でだけ答えられます。</p>{/if}
  </footer>
</div>

<style>
  .peek {
    display: flex;
    flex-direction: column;
    width: min(780px, calc(100vw - 32px));
    max-height: 100%;
    background: var(--sky-lift);
    border-radius: 14px;
    box-shadow: var(--shade);
    outline: none;
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 12px 10px 24px;
    border-bottom: 1px solid var(--wire);
  }
  h1 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 15px;
    line-height: 1.4;
  }
  h1 span {
    margin-left: 10px;
    color: var(--ink-soft);
    font-size: 13px;
    font-weight: 400;
  }
  .close {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 7px;
  }
  .close:hover {
    background: var(--sky-sink);
  }
  .close path {
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
  }
  .text {
    flex: 1;
    min-height: 120px;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .measure {
    max-width: 44em;
    margin: 0 auto;
    padding: 28px 24px 24px;
    font-size: 15px;
    line-height: 1.95;
  }
  footer {
    padding: 14px 24px 18px;
    background: var(--sky);
    flex: none;
    max-height: 45vh;
    overflow: auto;
  }
  .command {
    margin-bottom: 12px;
  }
  footer > p {
    margin: 0 0 10px;
    padding: 8px 11px;
    background: var(--call-wash);
    border-radius: 6px;
  }
</style>
