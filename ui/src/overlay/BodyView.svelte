<script lang="ts">
  import { useHost } from './host';
  import DOMPurify from 'dompurify';
  import { marked } from 'marked';
  import type { Body } from '../inbox/protocol';

  const host = useHost();
  let { body }: { body: Body } = $props();
  /** 本文は外部の文章を含みうる。通信や偽のボタンを作れる要素は通さない。 */
  const ALLOWED_TAGS = [
    'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'p', 'ul', 'ol', 'li', 'blockquote', 'pre', 'code',
    'table', 'thead', 'tbody', 'tr', 'th', 'td', 'strong', 'em', 'del', 'a', 'br', 'hr',
  ];
  const html = $derived(
    body.type === 'markdown'
      ? DOMPurify.sanitize(marked.parse(body.text, { async: false }), {
          ALLOWED_TAGS,
          ALLOWED_ATTR: ['href', 'start', 'align'],
          ALLOW_DATA_ATTR: false,
          ALLOW_ARIA_ATTR: false,
        })
      : '',
  );

  /** そのまま開くと、受信箱の画面ごと置き換わって書きかけが消える。 */
  function openOutside(event: MouseEvent) {
    const link = (event.target as Element).closest('a');
    if (!link) return;
    event.preventDefault();
    if (/^https?:\/\//i.test(link.getAttribute('href') ?? '')) host.openLink(link.href);
  }
</script>

{#if body.type === 'markdown'}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="prose" onclick={openOutside} onauxclick={openOutside}>{@html html}</div>
{:else}
  <figure>
    <pre>{body.rows.join('\n')}</pre>
    <figcaption>端末画面の写しです。続きは端末で確認できます。</figcaption>
  </figure>
{/if}

<style>
  .prose {
    overflow-wrap: anywhere;
  }
  .prose :global(:first-child) {
    margin-top: 0;
  }
  .prose :global(:is(p, ul, ol, pre, table)) {
    margin: 0 0 1em;
  }
  .prose :global(:is(h1, h2, h3)) {
    margin: 1.8em 0 0.5em;
    font-size: 1.12em;
    line-height: 1.5;
  }
  .prose :global(h1) {
    font-size: 1.35em;
  }
  .prose :global(:is(ul, ol)) {
    padding-left: 1.5em;
  }
  .prose :global(li + li) {
    margin-top: 0.25em;
  }
  .prose :global(:is(code, pre)) {
    font-family: var(--fixed);
    background: var(--sky-sink);
    border-radius: 4px;
  }
  .prose :global(code) {
    padding: 0.1em 0.35em;
  }
  .prose :global(pre) {
    padding: 0.8em 1em;
    overflow-x: auto;
  }
  .prose :global(pre code) {
    padding: 0;
  }
  .prose :global(a) {
    color: inherit;
    text-decoration-color: var(--ink-soft);
    text-underline-offset: 3px;
  }
  .prose :global(table) {
    border-collapse: collapse;
  }
  .prose :global(:is(th, td)) {
    padding: 0.4em 0.9em 0.4em 0;
    border-bottom: 1px solid var(--wire);
    text-align: left;
    vertical-align: top;
  }
  figure {
    margin: 0;
  }
  pre {
    margin: 0;
    padding: 10px 12px;
    overflow: auto;
    font: 12px/1.5 var(--fixed);
    background: var(--sky-sink);
    border-radius: 6px;
  }
  figcaption {
    margin-top: 6px;
    color: var(--ink-soft);
    font-size: 12px;
  }
</style>
