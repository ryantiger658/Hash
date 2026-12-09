// App updates for the installed web app (the service worker).
//
// The service worker keeps an offline copy of the app. When a new version is
// deployed, the browser downloads it in the background and it then *waits*:
// it never swaps itself in while a page is open, because that could happen
// mid-edit. Instead `updateReady` turns true and the UI shows an
// "Update ready — reload" button; clicking it calls `applyUpdate()`.
//
// Browsers only look for a new version when a page is opened, so we also ask
// every hour and whenever the tab comes back into view.
import { writable } from 'svelte/store'
import { registerSW } from 'virtual:pwa-register'

const CHECK_EVERY_MS = 60 * 60 * 1000

/** True once a newer version has been downloaded and is waiting. */
export const updateReady = writable(false)

let updateServiceWorker = null
let registration = null

/** Register the service worker (web only; the desktop app has none). */
export function startAppUpdates() {
  if (typeof window === 'undefined' || window.__TAURI__ || !('serviceWorker' in navigator)) return
  updateServiceWorker = registerSW({
    onNeedRefresh() {
      updateReady.set(true)
    },
    onRegisteredSW(_url, reg) {
      registration = reg ?? null
      setInterval(checkForAppUpdate, CHECK_EVERY_MS)
      document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible') checkForAppUpdate()
      })
    },
  })
}

/** Ask the server for a newer version. Harmless when offline. */
export function checkForAppUpdate() {
  registration?.update().catch(() => { /* offline or server down: try later */ })
}

/** Switch to the waiting version and reload the page. */
export function applyUpdate() {
  if (updateServiceWorker) updateServiceWorker(true)
  else window.location.reload()
}

/**
 * Compare two "MAJOR.MINOR.PATCH" versions (a leading "v" is allowed).
 * Returns -1, 0 or 1, or null when either is not a version.
 */
export function compareVersions(a, b) {
  const parse = (v) => {
    const m = /^v?(\d+)\.(\d+)\.(\d+)/.exec(String(v ?? ''))
    return m ? m.slice(1, 4).map(Number) : null
  }
  const x = parse(a)
  const y = parse(b)
  if (!x || !y) return null
  for (let i = 0; i < 3; i++) {
    if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1
  }
  return 0
}
