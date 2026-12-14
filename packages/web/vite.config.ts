import adapter from '@sveltejs/adapter-bun';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter({ serverOptions: { hostname: '127.0.0.1' } }),
			preprocess: vitePreprocess(),
		}),
		tailwindcss(),
	],
	clearScreen: false,
	server: {
		port: 3000,
	},
	ssr: {
		external: ['stream'],
	},
});
