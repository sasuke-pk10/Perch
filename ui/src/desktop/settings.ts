import '@fontsource/biz-udpgothic/400.css';
import '@fontsource/biz-udpgothic/700.css';
import { mount } from 'svelte';
import { app } from './app';
import SettingsPage from './Settings.svelte';

mount(SettingsPage, { target: document.body, props: { first: await app.settings() } });
