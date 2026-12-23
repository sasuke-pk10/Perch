<script lang="ts">
  import { onMount } from 'svelte';
  import Perch from '../overlay/Perch.svelte';
  import { app, desktopHost, desktopLink, type Anchor, type Settings } from './app';

  interface Props {
    settings: Settings;
    anchor: Anchor | null;
  }
  let { settings: first, anchor: firstAnchor }: Props = $props();
  // svelte-ignore state_referenced_locally
  let settings = $state.raw(first);
  // svelte-ignore state_referenced_locally
  let anchor = $state.raw(firstAnchor);
  // 名前を変えたら、つなぎ直して全体を受け取り直す。
  const link = $derived.by(() => {
    const { projects } = settings;
    return desktopLink(() => projects);
  });
  const host = desktopHost();

  /** タスクバーを自動的に隠す設定では、画面の下端に浮かべる。 */
  const MIN_HEIGHT = 48;
  const place = $derived.by(() => {
    if (!anchor || anchor.covered) return undefined;
    const css = (size: number) => size / devicePixelRatio;
    return {
      right: css(anchor.monitor.right - anchor.right),
      height: Math.max(MIN_HEIGHT, css(anchor.taskbar.bottom - anchor.taskbar.top)),
    };
  });

  onMount(() => {
    const stops = [app.onSettings((next) => (settings = next)), app.onAnchor((next) => (anchor = next))];
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  });
</script>

<div class={['slot', { hidden: !place }]} style:right="{place?.right ?? 0}px" style:height="{place?.height ?? MIN_HEIGHT}px">
  {#key link}
    <Perch {link} {host} theme={anchor?.dark ? 'dark' : 'light'} look={settings.look} volume={settings.volume} />
  {/key}
</div>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    overflow: hidden;
    background: transparent;
    user-select: none;
  }
  :global(textarea, .peek .body, .peek pre) {
    user-select: text;
  }
  .slot {
    position: fixed;
    bottom: 0;
    display: flex;
    align-items: center;
    padding-right: 6px;
  }
  .hidden {
    display: none;
  }
</style>
