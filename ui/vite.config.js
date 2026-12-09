import { defineConfig } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import { VitePWA } from 'vite-plugin-pwa'

// ── Startup files for the PWA precache ──────────────────────────────────────
// The service worker should precache only what the app needs to start: entry
// chunks and everything they import statically (plus their CSS). Chunks loaded
// on demand — Mermaid and its diagram engines, ~3 MB — are left out and cached
// on first use instead (see runtimeCaching below).
const startupFiles = new Set()

function collectStartupFiles() {
  return {
    name: 'hash-collect-startup-files',
    apply: 'build',
    generateBundle(_options, bundle) {
      startupFiles.clear()
      const visit = (fileName) => {
        const chunk = bundle[fileName]
        if (!chunk || startupFiles.has(fileName)) return
        startupFiles.add(fileName)
        if (chunk.type !== 'chunk') return
        chunk.imports.forEach(visit)
        chunk.viteMetadata?.importedCss?.forEach((css) => startupFiles.add(css))
      }
      for (const [fileName, chunk] of Object.entries(bundle)) {
        if (chunk.type === 'chunk' && chunk.isEntry) visit(fileName)
      }
    },
  }
}

/** Drop lazily loaded JS/CSS chunks from the precache manifest. */
function precacheStartupOnly(entries) {
  const manifest = entries.filter(
    (entry) => !/^assets\/.*\.(js|css)$/.test(entry.url) || startupFiles.has(entry.url),
  )
  return { manifest, warnings: [] }
}

export default defineConfig({
  plugins: [
    svelte(),
    collectStartupFiles(),
    VitePWA({
      // 'prompt': a downloaded update waits until the user clicks
      // "Update ready — reload" (see src/lib/pwa.js). It never reloads the
      // page on its own, so an update can't interrupt typing.
      registerType: 'prompt',
      // Registered from src/lib/pwa.js instead of an injected script.
      injectRegister: false,
      // Only generate the service worker for the server build target.
      // In dev (Tauri/desktop) builds the SW is not needed.
      disable: process.env.BUILD_TARGET !== 'server',
      manifest: {
        name: '#ash',
        short_name: '#ash',
        description: 'Self-hosted, offline-first markdown knowledge base',
        theme_color: '#000000',
        background_color: '#000000',
        display: 'standalone',
        start_url: '/',
        icons: [
          {
            src: '/android-chrome-192x192.png',
            sizes: '192x192',
            type: 'image/png',
          },
          {
            src: '/android-chrome-512x512.png',
            sizes: '512x512',
            type: 'image/png',
            purpose: 'any maskable',
          },
          {
            src: '/apple-touch-icon.png',
            sizes: '180x180',
            type: 'image/png',
          },
        ],
      },
      workbox: {
        // Cache the app shell (HTML, JS, CSS, fonts) for offline load.
        // Vault content is NOT cached — it always comes from the server.
        globPatterns: ['**/*.{js,css,html,ico,png,woff,woff2}'],
        manifestTransforms: [precacheStartupOnly],
        // On-demand chunks are cached the first time they load. Their names
        // contain a content hash, so a cached copy never goes stale.
        // API calls are never cached — vault data must always be fresh.
        runtimeCaching: [
          {
            urlPattern: /\/assets\/.*\.(?:js|css)$/,
            handler: 'CacheFirst',
            options: {
              cacheName: 'hash-lazy-chunks',
              expiration: { maxEntries: 200, maxAgeSeconds: 60 * 60 * 24 * 90 },
            },
          },
        ],
        // The SPA navigation fallback must not swallow top-level browser
        // navigations under /api/ (OIDC login/callback redirects, MCP).
        // Without this, the service worker intercepts window.location
        // navigations like /api/auth/oidc/login and serves the cached
        // index.html instead of letting the server's redirect reach Authentik.
        navigateFallbackDenylist: [/^\/api\//, /^\/mcp/],
      },
    }),
  ],

  // When building for the server, output to server/static so Axum can serve it.
  // When building for the desktop, Tauri picks up the dist/ directory.
  build: {
    outDir: process.env.BUILD_TARGET === 'server' ? '../server/static' : 'dist',
    emptyOutDir: true,
  },

  server: {
    port: 5173,
    // Proxy API calls to the Rust server during development.
    proxy: {
      '/api': {
        target: 'http://localhost:3535',
        changeOrigin: true,
      },
    },
  },
})
