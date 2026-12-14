import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [tailwindcss(), sveltekit()],
  optimizeDeps: {
    // Lazy routes load individual ESM icons. Discovering them mid-navigation can
    // invalidate the optimized modules the browser is still loading.
    exclude: ['@lucide/svelte'],
  },
});
