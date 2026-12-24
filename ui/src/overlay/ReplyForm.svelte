<script lang="ts">
  import type { Answer, Item, Selection, TerminalKey } from '../inbox/protocol';
  import { asksSame } from '../inbox/inbox';
  import Bird from './Bird.svelte';
  import Check from './Check.svelte';
  import type { Draft } from './drafts';
  import { alight } from './motion';

  interface Props {
    item: Item;
    draft: Draft;
    enabled: boolean;
    speed: number;
    look: 'bird' | 'dot';
    /** 要約が見えない場所では、質問が1つでも質問文を出す。 */
    showQuestion?: boolean;
    onanswer: (answer: Answer) => void;
  }
  let { item, draft = $bindable(), enabled, speed, look, showQuestion = false, onanswer }: Props = $props();

  const placeholder = $derived(
    {
      question: 'ほかの答えを書く',
      approval: '拒否する理由を添える（任意）',
      plan: '直してほしい点を書く',
      waiting: '返答を書く',
      done: '続けて指示する',
      error: '続けて指示する',
    }[item.kind],
  );
  const questions = $derived(item.kind === 'question' ? item.questions : []);
  const single = $derived(questions.length === 1 && !questions[0]!.multiSelect);
  const textOf = (index: number) => (draft.texts[index] ?? '').trim();
  const text = $derived(textOf(0));

  const selections = $derived(
    questions.map((_, index): Selection => {
      const written = textOf(index);
      return { optionIndexes: chosenOf(index), ...(written ? { text: written } : {}) };
    }),
  );
  const complete = $derived(selections.every((entry) => entry.optionIndexes.length > 0 || entry.text));

  /** 1つだけ選ぶ質問では、書いた答えが選択肢の代わりになる。 */
  const textReplacesOptions = (index: number) => !questions[index]!.multiSelect && textOf(index) !== '';
  const chosenOf = (index: number) => (textReplacesOptions(index) ? [] : (draft.chosen[index] ?? []));

  function choose(question: number, option: number) {
    const before = draft.chosen[question] ?? [];
    const after = !questions[question]!.multiSelect
      ? [option]
      : before.includes(option)
        ? before.filter((index) => index !== option)
        : [...before, option].sort((a, b) => a - b);
    draft = { ...draft, chosen: { ...draft.chosen, [question]: after } };
    if (single) onanswer({ type: 'selections', selections: [{ optionIndexes: after }] });
  }

  function sendText() {
    if (!enabled) return;
    if (item.kind === 'question') {
      if (complete) onanswer({ type: 'selections', selections });
    } else if (text) {
      onanswer(
        item.kind === 'plan' || item.kind === 'approval'
          ? { type: 'decision', approve: false, feedback: text }
          : { type: 'text', text },
      );
    }
  }

  function decide(approve: boolean) {
    onanswer({ type: 'decision', approve, ...(!approve && text ? { feedback: text } : {}) });
  }

  function onkeydown(event: KeyboardEvent) {
    const composing = event.isComposing || event.keyCode === 229;
    if (event.key !== 'Enter' || event.shiftKey || composing) return;
    event.preventDefault();
    sendText();
  }

  /** 利用者が確かめた画面。自分のキー以外で尋ねる内容が変わったら、もう一度確かめてもらう。 */
  const screen = $derived(item.body?.type === 'screen' ? item.body.rows : []);
  // svelte-ignore state_referenced_locally
  let confirmed = $state.raw(screen);
  let pressed = false;
  const isNew = $derived(!asksSame(confirmed, screen));
  $effect(() => {
    if (!enabled || !pressed) return;
    pressed = false;
    confirmed = screen;
  });
  function press(key: TerminalKey) {
    pressed = true;
    onanswer({ type: 'key', key, screen });
  }

  const keys: [TerminalKey, string][] = [
    ['up', '↑'],
    ['down', '↓'],
    ['enter', 'Enter'],
    ['escape', 'Esc'],
  ];
</script>

{#snippet input(index: number)}
  <textarea
    rows="1"
    {placeholder}
    aria-label={questions.length > 1 ? `${questions[index]!.header}: ${placeholder}` : placeholder}
    value={draft.texts[index] ?? ''}
    oninput={(event) => (draft = { ...draft, texts: { ...draft.texts, [index]: event.currentTarget.value } })}
    {onkeydown}
  ></textarea>
{/snippet}

<div class="reply">
  {#each questions as question, index (index)}
    <fieldset disabled={!enabled || textReplacesOptions(index)}>
      {#if questions.length > 1 || showQuestion}<legend>{question.text}</legend>{/if}
      {#each question.options as option, optionIndex (optionIndex)}
        {const chosen = $derived(chosenOf(index).includes(optionIndex))}
        <button
          class={['option', { chosen }]}
          aria-pressed={single && !chosen ? undefined : chosen}
          onclick={() => choose(index, optionIndex)}
        >
          <span class="number">{#if chosen}<Check />{:else}{optionIndex + 1}{/if}</span>
          <span>
            <b>{option.label}</b>
            {#if option.description}<small>{option.description}</small>{/if}
          </span>
          {#if chosen}
            <span class="perched" in:alight={{ duration: 420 * speed }}><Bird color="var(--chosen)" activity="working" {look} size={18} /></span>
          {/if}
        </button>
      {/each}
    </fieldset>
    {@render input(index)}
  {/each}

  {#if item.kind === 'waiting'}
    <div class="keys" role="group" aria-label="端末へキーを送る">
      {#if isNew}
        <span>端末の画面が変わりました。</span>
        <button class="act" onclick={() => (confirmed = screen)}>いまの画面を確かめた</button>
      {:else}
        {#each keys as [key, label] (key)}
          <button class="act" disabled={!enabled} onclick={() => press(key)}>{label}</button>
        {/each}
      {/if}
    </div>
  {/if}

  {#if item.kind !== 'question'}{@render input(0)}{/if}

  <div class="acts">
    {#if item.kind === 'approval'}
      <button class="act main" disabled={!enabled} onclick={() => decide(true)}>許可する</button>
      <button class="act" disabled={!enabled} onclick={() => decide(false)}>{text ? '理由を添えて拒否' : '拒否する'}</button>
    {:else if item.kind === 'plan'}
      <button class={['act', { main: !text }]} disabled={!enabled || !!text} onclick={() => decide(true)}>計画を承認</button>
      <button class={['act', { main: text }]} disabled={!enabled} onclick={() => decide(false)}>{text ? '修正を伝える' : '差し戻す'}</button>
    {:else}
      <button class="act main" disabled={!enabled || (item.kind === 'question' ? !complete : !text)} onclick={sendText}>
        送信
      </button>
    {/if}
  </div>
</div>

<style>
  .reply {
    display: grid;
    gap: 10px;
  }
  fieldset {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  legend {
    padding: 0 0 4px;
    font-weight: 700;
  }
  .option {
    display: flex;
    position: relative;
    gap: 10px;
    /* 右端は、選んだ時に鳥がとまる場所。 */
    padding: 7px 40px 7px 6px;
    border-radius: 7px;
    text-align: left;
    transition: background calc(var(--t) * 120ms);
  }
  fieldset:disabled .option {
    opacity: 0.5;
  }
  .option:not(:disabled, .chosen):hover {
    background: var(--sky-sink);
  }
  /* 下の線は、鳥がとまる電線。 */
  fieldset .option.chosen {
    background: var(--chosen-wash);
    border-radius: 7px 7px 0 0;
    box-shadow: inset 0 -2px var(--chosen);
    opacity: 1;
    transition: none;
  }
  .perched {
    position: absolute;
    right: 14px;
    bottom: -5px;
    pointer-events: none;
  }
  .number {
    display: flex;
    flex: none;
    justify-content: flex-end;
    align-self: flex-start;
    width: 1.6em;
    color: var(--ink-soft);
    font-family: var(--fixed);
  }
  .option b {
    display: block;
  }
  .option small {
    display: block;
    color: var(--ink-soft);
    font-size: 12px;
    line-height: 1.5;
  }
  .keys,
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  textarea {
    display: block;
    width: 100%;
    max-height: 180px;
    padding: 7px 10px;
    resize: none;
    field-sizing: content;
    font: inherit;
    color: inherit;
    background: var(--sky-lift);
    border: 1px solid var(--wire);
    border-radius: 7px;
  }
  textarea::placeholder {
    color: var(--ink-soft);
  }
  textarea:focus {
    outline: 2px solid var(--ink);
    outline-offset: -1px;
    border-color: transparent;
  }
</style>
