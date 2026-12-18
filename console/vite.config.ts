import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// In dev, the console runs on Vite and proxies API calls to floord (`cargo run -p floord`).
// In production, floord serves the built files itself (server.console_dir).
const floord = process.env.FLOORD_URL ?? 'http://127.0.0.1:8080'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, './src'),
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/v1': { target: floord, ws: true },
      '/healthz': floord,
      '/readyz': floord,
    },
  },
})
