import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [svelte()],
  build: {
    // WebView2 は常に新しいので、古いブラウザ向けの変換はしない。
    target: 'esnext',
    rollupOptions: { input: ['overlay.html', 'settings.html'] },
  },
});
