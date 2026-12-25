import '@fontsource/biz-udgothic/400.css';
import '@fontsource/biz-udpgothic/400.css';
import '@fontsource/biz-udpgothic/700.css';
import { mount } from 'svelte';
import { app } from './app';
import Overlay from './Overlay.svelte';

mount(Overlay, { target: document.body, props: { settings: await app.settings() } });
