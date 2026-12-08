/**
 * #ash API client.
 * All requests include the stored API key as a Bearer token.
 *
 * In the browser (served by Axum) all paths are relative — /api/...
 * In the Tauri desktop app the webview loads from the app bundle, so
 * relative paths don't reach the server.  We store the server origin in
 * localStorage and prepend it to every request when present.
 */

const API_KEY_STORAGE    = 'hash-api-key'
const SERVER_URL_STORAGE = 'hash-server-url'

export function getApiKey() {
  return localStorage.getItem(API_KEY_STORAGE) ?? ''
}

export function saveApiKey(key) {
  localStorage.setItem(API_KEY_STORAGE, key.trim())
}

export function clearApiKey() {
  localStorage.removeItem(API_KEY_STORAGE)
}

export function hasApiKey() {
  return !!getApiKey()
}

/** Returns the stored server origin (e.g. "http://192.168.1.10:3535"), or '' in browser mode. */
export function getServerUrl() {
  return localStorage.getItem(SERVER_URL_STORAGE) ?? ''
}

export function saveServerUrl(url) {
  // Strip trailing slash so we can always do `${base}/api/...`
  localStorage.setItem(SERVER_URL_STORAGE, url.trim().replace(/\/+$/, ''))
}

export function clearServerUrl() {
  localStorage.removeItem(SERVER_URL_STORAGE)
}

// Encode a vault-relative path for use in a URL.
// Encodes each segment individually to preserve forward slashes.
function encodePath(path) {
  return path.split('/').map(encodeURIComponent).join('/')
}

export class AuthError extends Error {}

async function request(method, path, body = null) {
  const headers = { Authorization: `Bearer ${getApiKey()}` }

  let bodyToSend = null
  if (typeof body === 'string') {
    headers['Content-Type'] = 'text/plain; charset=utf-8'
    bodyToSend = body
  } else if (body instanceof Uint8Array) {
    headers['Content-Type'] = 'application/octet-stream'
    bodyToSend = body
  } else if (body !== null) {
    headers['Content-Type'] = 'application/json'
    bodyToSend = JSON.stringify(body)
  }

  const base = getServerUrl() // '' in browser, 'http://host:port' in desktop
  const res = await fetch(`${base}/api${path}`, { method, headers, body: bodyToSend })

  if (res.status === 401) throw new AuthError('Invalid API key')
  if (!res.ok) throw new Error(`HTTP ${res.status}: ${await res.text()}`)
  return res
}

export const api = {
  /** Public browser-auth status: OIDC availability and current cookie session. */
  authStatus: () => fetch(`${getServerUrl()}/api/auth/status`).then(r => r.json()),

  /** Clear the browser OIDC session cookie. */
  logout: () => fetch(`${getServerUrl()}/api/auth/logout`, { method: 'POST' }),
  /** GET /api/files — list all vault files with metadata */
  listFiles: () => request('GET', '/files').then(r => r.json()),

  /** GET /api/files/{path} — fetch a single file as text */
  getFile: (path) => request('GET', `/files/${encodePath(path)}`).then(r => r.text()),

  /** PUT /api/files/{path} — create or overwrite a file */
  putFile: (path, content) => request('PUT', `/files/${encodePath(path)}`, content),

  /** DELETE /api/files/{path} — move a file to the trash.
   *  `{ permanent: true }` skips the trash (blank journal cleanup only). */
  deleteFile: (path, { permanent = false } = {}) =>
    request('DELETE', `/files/${encodePath(path)}${permanent ? '?permanent=true' : ''}`),

  /** DELETE /api/dirs/{path} — recursively delete a directory */
  deleteDir: (path) => request('DELETE', `/dirs/${encodePath(path)}`),

  /** POST /api/files/rename — rename or move a file or directory.
   *  Wiki-links pointing at moved notes are rewritten unless updateLinks is false.
   *  Returns `{ updated_links_in: [path, ...] }`. */
  renameFile: (from, to, updateLinks = true) =>
    request('POST', '/files/rename', { from, to, update_links: updateLinks }).then(r => r.json()),

  // ── Trash ────────────────────────────────────────────────────────────────
  /** GET /api/trash — `{ items: [{ id, original_path, deleted_at, is_dir, size }], retention_days }` */
  listTrash: () => request('GET', '/trash').then(r => r.json()),
  /** POST /api/trash/{id}/restore — `{ restored_path }` */
  restoreTrash: (id) => request('POST', `/trash/${encodeURIComponent(id)}/restore`).then(r => r.json()),
  /** DELETE /api/trash/{id} — delete one item forever */
  deleteTrashItem: (id) => request('DELETE', `/trash/${encodeURIComponent(id)}`),
  /** DELETE /api/trash — empty the trash */
  emptyTrash: () => request('DELETE', '/trash').then(r => r.json()),

  // ── Note history ─────────────────────────────────────────────────────────
  /** GET /api/history?path= — `{ versions: [{ id, size }] }`, newest first; id = unix ms */
  listHistory: (path) => request('GET', `/history?path=${encodeURIComponent(path)}`).then(r => r.json()),
  /** GET /api/history/version?path=&id= — the text of one version */
  getVersion: (path, id) =>
    request('GET', `/history/version?path=${encodeURIComponent(path)}&id=${id}`).then(r => r.text()),
  /** POST /api/history/restore — make a version current (current text is kept as a version) */
  restoreVersion: (path, id) => request('POST', '/history/restore', { path, id }),

  /** GET /api/backlinks?path= — `{ backlinks: [{ source, contexts: [line] }] }` */
  backlinks: (path) => request('GET', `/backlinks?path=${encodeURIComponent(path)}`).then(r => r.json()),

  /** GET /api/version — `{ current, latest, update_available, release_url }` */
  version: () => request('GET', '/version').then(r => r.json()),

  /** GET /api/search?q= — full-text search across the vault.
   *  Returns `{ total, results: [{ path, title, score, snippets }] }`. */
  search: (q, limit = 20, offset = 0) =>
    request('GET', `/search?q=${encodeURIComponent(q)}&limit=${limit}&offset=${offset}`)
      .then(r => r.json()),

  /** POST /api/auth/session — exchange API key for a short-lived image session token */
  createSession: () => request('POST', '/auth/session').then(r => r.json()),

  /** POST /api/ui-config — update mutable UI settings (partial patch) */
  postUiConfig: (patch) => request('POST', '/ui-config', patch).then(r => r.json()),

  /** GET /api/ui-config — public, returns accent color + default theme */
  uiConfig: () => fetch(`${getServerUrl()}/api/ui-config`).then(r => r.json()),

  /** GET /api/checksum/{path} — fast single-file change detection (checksum + modified) */
  fileChecksum: (path) => request('GET', `/checksum/${encodePath(path)}`).then(r => r.json()),
}
