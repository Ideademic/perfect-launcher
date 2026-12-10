import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'
import { fileURLToPath } from 'node:url'

const page = (f: string) => fileURLToPath(new URL(f, import.meta.url))

// https://vite.dev/config/
// Two pages: the launcher, and Perfect Source Tool (its own window, Settings → Advanced),
// so the tool's code never loads with the launcher.
export default defineConfig({
  plugins: [svelte()],
  build: {
    rollupOptions: {
      input: {
        main: page('./index.html'),
        sourceTool: page('./source-tool.html'),
      },
    },
  },
})
