<script lang="ts">
  import { onMount } from 'svelte';
  import { devicePixelRatio } from 'svelte/reactivity/window';
  import Perch from '../overlay/Perch.svelte';
  import { app, desktopHost, desktopLink, type Anchor, type Settings } from './app';

  interface Props {
    settings: Settings;
  }
  let { settings: first }: Props = $props();
  // svelte-ignore state_referenced_locally
  let settings = $state.raw(first);
  let anchor = $state.raw<Anchor | null>(null);
  const link = desktopLink(() => settings.projects);
  const host = desktopHost();
  let away = $state(false);

  /** 隠れているなど、下端にタスクバーがない時も、この高さの所に浮かべる。 */
  const MIN_HEIGHT = 48;
  /** 右隣のアイコンとのすき間。 */
  const GAP = 6;
  const place = $derived.by(() => {
    if (!anchor || anchor.covered) return undefined;
    const css = (size: number) => size / (devicePixelRatio.current ?? 1);
    const taskbar = css(anchor.taskbar.bottom - anchor.taskbar.top);
    const floating = taskbar < MIN_HEIGHT / 2;
    return {
      floating,
      right: css(anchor.monitor.right - anchor.right) + GAP,
      room: anchor.room === null ? null : css(anchor.room) - GAP,
      bar: floating ? MIN_HEIGHT : taskbar,
    };
  });

  onMount(() => {
    const stops = [
      app.onSettings((next) => {
        settings = next;
        // 変えた名前を、届いているものにも付け直す。
        void app.attach();
      }),
      app.onLeave(() => (away = true)),
      app.onAnchor((next) => {
        anchor = next;
        // 移った先に置いてから、降りる動きを始める。
        requestAnimationFrame(() => (away = false));
      }),
    ];
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  });
</script>

<div class={['slot', { hidden: !place }]} style:right="{place?.right ?? 0}px">
  <Perch {link} {host} theme={anchor?.dark ? 'dark' : 'light'} look={settings.look} floating={place?.floating} bar={place?.bar} room={place?.room} {away} hidden={!place} volume={settings.volume} />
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
    align-items: flex-end;
  }
  .hidden {
    display: none;
  }
</style>
