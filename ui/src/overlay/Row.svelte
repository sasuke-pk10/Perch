<script lang="ts">
  import { slide } from 'svelte/transition';
  import { canReply, isSettled, needsAnswer, type Inbox } from '../inbox/inbox';
  import type { Answer, Item, Session } from '../inbox/protocol';
  import Bird from './Bird.svelte';
  import BodyView from './BodyView.svelte';
  import Command from './Command.svelte';
  import Check from './Check.svelte';
  import type { Draft } from './drafts';
  import ReplyForm from './ReplyForm.svelte';
  import { answerText, deliveryNote, elapsed, kindLabel } from './wording';

  interface Props {
    inbox: Inbox;
    item: Item;
    session: Session;
    hint: string;
    color: string;
    open: boolean;
    now: number;
    speed: number;
    look: 'bird' | 'dot';
    draft: Draft;
    ontoggle: () => void;
    onanswer: (answer: Answer) => void;
    onpeek: () => void;
    onjump: () => void;
    ondismiss: () => void;
  }
  let {
    inbox, item, session, hint, color, open, now, speed, look,
    draft = $bindable(),
    ontoggle, onanswer, onpeek, onjump, ondismiss,
  }: Props = $props();

  const settled = $derived(isSettled(inbox, item));
  const reply = $derived(inbox.deliveries[item.id]);
  const delivery = $derived(reply?.state);
  /** キーは答えそのものではないので、何を押したかは残さない。 */
  const told = $derived(
    reply && reply.answer.type !== 'key' && (delivery === 'sending' || delivery === 'delivered')
      ? answerText(item, reply.answer)
      : undefined,
  );
  const posture = $derived(
    settled || item.kind === 'done' ? 'idle' : item.kind === 'error' ? 'failed' : 'waiting',
  );
</script>

<article class={{ open, settled }}>
  <button class="head" aria-expanded={open} disabled={settled} onclick={ontoggle}>
    <Bird {color} wire activity={posture} {look} offline={inbox.connection === 'lost'} />
    <span class="lines">
      <span class="who">
        <b>{session.project}</b>
        {#if hint}<span class="hint">{hint}</span>{/if}
        <span class={['kind', { call: posture === 'waiting', fault: posture === 'failed' }]}>
          {kindLabel[item.kind]}
        </span>
        <time>{elapsed(item.createdAt, now)}</time>
      </span>
      <span class="summary">
        {#if item.resolvedInTerminal}端末で回答済み
        {:else if told !== undefined}
          <span class="told"><Check /><b>{told}</b><span>{delivery === 'sending' ? '送っています' : '届きました'}</span></span>
        {:else if delivery === 'sending'}送っています
        {:else}{item.summary}{/if}
      </span>
    </span>
  </button>

  {#if open && !settled}
    <div class="detail" transition:slide={{ duration: 220 * speed }}>
      {#if item.kind === 'approval'}
        <Command tool={item.tool} command={item.command} />
      {:else if item.body?.type === 'screen'}
        <BodyView body={item.body} />
      {/if}

      {#if deliveryNote(delivery, session.cli, item.kind)}
        <p class="note" role="status">{deliveryNote(delivery, session.cli, item.kind)}</p>
      {:else if !item.replyable}
        <p class="note">この項目は端末でだけ答えられます。</p>
      {/if}

      {#if item.replyable}
        <ReplyForm {item} bind:draft enabled={canReply(inbox, item)} {speed} {look} {onanswer} />
      {/if}

      <p class="more">
        {#if item.body}
          <button class="link" onclick={onpeek}>{item.kind === 'approval' ? '内容をすべて見る' : item.body.type === 'markdown' ? '全文を開く' : '画面を大きく開く'}</button>
        {/if}
        <button class="link" onclick={onjump}>ターミナルへ移動</button>
        {#if !needsAnswer(item.kind) || item.kind === 'waiting'}
          <button class="link" onclick={ondismiss}>片付ける</button>
        {/if}
      </p>
    </div>
  {/if}
</article>

<style>
  article {
    position: relative;
  }
  .who {
    transition: opacity calc(var(--t) * 300ms);
  }
  /* 何と答えたかは、片付くまで読めるように薄くしない。 */
  .settled .who {
    opacity: 0.6;
  }
  .head {
    display: flex;
    gap: 12px;
    width: 100%;
    padding: 9px 16px 9px 14px;
    text-align: left;
    transition: background calc(var(--t) * 120ms);
  }
  article .head:disabled {
    opacity: 1;
  }
  .head:not(:disabled):hover {
    background: color-mix(in srgb, var(--sky), var(--ink) 5%);
  }
  .head:focus-visible {
    outline-offset: -3px;
  }
  .lines {
    flex: 1;
    min-width: 0;
  }
  .who {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .who b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hint {
    overflow: hidden;
    color: var(--ink-soft);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kind {
    flex: none;
    color: var(--ink-soft);
  }
  .call {
    color: var(--call);
    font-weight: 700;
  }
  .fault {
    color: var(--fault);
    font-weight: 700;
  }
  time {
    margin-left: auto;
    flex: none;
    color: var(--ink-soft);
    font-size: 12px;
  }
  .summary {
    display: block;
    overflow: hidden;
    color: var(--ink-soft);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .told {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .told b {
    overflow: hidden;
    color: var(--ink);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .told span {
    flex: none;
    font-size: 12px;
  }
  .open .summary {
    color: var(--ink);
    white-space: normal;
  }
  .detail {
    display: grid;
    gap: 10px;
    padding: 2px 16px 14px 46px;
  }
  .note {
    margin: 0;
    padding: 8px 11px;
    background: var(--call-wash);
    border-radius: 6px;
  }
  .more {
    display: flex;
    gap: 16px;
    margin: 0;
  }
</style>
