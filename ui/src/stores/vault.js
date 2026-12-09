/**
 * Vault state store for #ash.
 * Holds the file list, selected file, editor content, and save status.
 */
import { writable, derived, get } from 'svelte/store'
import { api } from '../lib/api.js'
import { parseFrontmatter, normalizeArray } from '../lib/frontmatter.js'

// ── Raw stores ────────────────────────────────────────────────────────────────

export const files = writable([])           // FileEntry[] from server
export const selectedPath = writable(null)  // vault-relative path of open file
export const fileContent = writable('')     // current editor content
export const savedContent = writable('')    // content as last saved to server
export const isLoading = writable(false)
/** True while the selected note's text is being fetched. The editor is
 *  read-only meanwhile, so nothing typed can be overwritten by the load or
 *  saved to the wrong note. */
export const noteLoading = writable(false)
let loadSeq = 0
/** Bumped on every selectFile call, so slow background navigation (e.g.
 *  creating today's journal) can tell the user has opened something else. */
let navSeq = 0
export const saveStatus = writable('idle')  // 'idle' | 'saving' | 'saved' | 'error'

/**
 * Active poll interval in seconds. Updated from server config on login and
 * whenever the user changes it in the settings panel. App.svelte watches this
 * reactively to restart the polling timer with the correct interval.
 */
export const pollIntervalSecs = writable(10)

/**
 * True when the currently open file has been modified on the server while the
 * editor has unsaved local changes. Cleared on reload or discard.
 */
export const remoteChangeAvailable = writable(false)

/**
 * Maps alias (lowercase) → vault path.
 * Built up as files are opened — not complete until each file is visited at least once.
 */
export const aliasMap = writable(new Map())

// ── Derived ───────────────────────────────────────────────────────────────────

/** True when the editor has unsaved changes. */
export const isDirty = derived(
  [fileContent, savedContent],
  ([$fc, $sc]) => $fc !== $sc
)

/** The FileEntry for the currently open file, or null. */
export const selectedFile = derived(
  [files, selectedPath],
  ([$files, $path]) => $files.find(f => f.path === $path) ?? null
)

/**
 * File tree built from the flat file list.
 * Each node: { name, path, isDir, pinned?, children? }
 */
export const fileTree = derived(files, ($files) => buildTree($files))

/** Flat list of pinned markdown notes, in path order. */
export const pinnedFiles = derived(files, ($files) =>
  $files.filter(f => !f.isDir && f.pinned)
)

/**
 * Map of tag name → sorted array of vault-relative file paths.
 * Built from the `tags` field on each FileEntry (populated by peek_tags on the server).
 * Sorted alphabetically by tag name.
 */
export const tagIndex = derived(files, ($files) => {
  const map = new Map()
  for (const f of $files) {
    if (f.isDir || !f.tags?.length) continue
    for (const tag of f.tags) {
      if (!map.has(tag)) map.set(tag, [])
      map.get(tag).push(f.path)
    }
  }
  return new Map([...map.entries()].sort(([a], [b]) => a.localeCompare(b)))
})

// ── Actions ───────────────────────────────────────────────────────────────────

/** Fetch the full file list from the server. */
export async function loadVault() {
  isLoading.set(true)
  try {
    const result = await api.listFiles()
    files.set(Array.isArray(result) ? result : [])
  } finally {
    isLoading.set(false)
  }
}

const MONTHS = ['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec']

const JOURNAL_PATH_RE = /^journal\/(\d{4})\/[A-Za-z]{3}\/(\d{2})-(\d{2})-(\d{4})\.md$/

/**
 * Starting text for a new daily journal entry. The file keeps its
 * MM-DD-YYYY name; the title and heading use a readable date, and tags group
 * entries by journal, year, and month (e.g. journal, 2026, 2026-12).
 */
export function journalTemplate(date) {
  const yyyy = date.getFullYear()
  const mm = String(date.getMonth() + 1).padStart(2, '0')
  const title = date.toLocaleDateString(undefined, {
    weekday: 'long', year: 'numeric', month: 'long', day: 'numeric',
  })
  return `---\ntitle: "${title}"\ntags: [journal, ${yyyy}, ${yyyy}-${mm}]\n---\n\n# ${title}\n\n`
}

/** Open today's journal entry, creating it if it doesn't exist yet. */
export async function openTodayJournal() {
  const today = new Date()
  const yyyy  = today.getFullYear()
  const mm    = String(today.getMonth() + 1).padStart(2, '0')
  const dd    = String(today.getDate()).padStart(2, '0')
  const mon   = MONTHS[today.getMonth()]
  const datestamp = `${mm}-${dd}-${yyyy}`
  const path = `journal/${yyyy}/${mon}/${datestamp}.md`

  // Ask the server rather than trusting the cached file list: the entry may
  // have been created on another device (must not be overwritten) or deleted
  // elsewhere (must be recreated) since the last poll.
  try {
    await selectFile(path)
    return
  } catch {
    // Not on the server yet — create it below.
  }
  const nav = navSeq
  await api.putFile(path, journalTemplate(today))
  await loadVault()
  // If the user opened another note while we were creating this one, don't
  // pull them back to the journal.
  if (navSeq !== nav) return
  await selectFile(path)
}

/** Open a file: fetch its content and set it as the active editor document. */
export async function selectFile(path) {
  navSeq++
  // Silently delete the previous journal entry if it's still blank
  const prevPath = get(selectedPath)
  if (prevPath && prevPath !== path && isBlankJournal(prevPath, get(savedContent))) {
    // Permanent: a blank auto-created journal is not worth keeping in the trash.
    api.deleteFile(prevPath, { permanent: true }).then(() => loadVault()).catch(() => {})
  }

  selectedPath.set(path)
  // Never show (or let auto-save write) the previous note under the new path.
  fileContent.set('')
  savedContent.set('')

  // Non-markdown assets (images, attachments) are shown in the AssetViewer —
  // no text content to fetch or edit.
  if (!path.endsWith('.md')) return

  const seq = ++loadSeq
  noteLoading.set(true)
  let text
  try {
    text = await api.getFile(path)
  } finally {
    if (seq === loadSeq) noteLoading.set(false)
  }
  // A newer selection started while this one was loading: drop this result.
  if (seq !== loadSeq || get(selectedPath) !== path) return
  fileContent.set(text)
  savedContent.set(text)

  // Cache any aliases declared in frontmatter for wiki-link resolution
  const { meta } = parseFrontmatter(text)
  const aliases = normalizeArray(meta.aliases ?? meta.alias)
  if (aliases.length) {
    aliasMap.update(m => {
      const next = new Map(m)
      for (const a of aliases) next.set(a.toLowerCase(), path)
      return next
    })
  }
}

/**
 * Upload a FileList into the vault under targetFolder.
 * Each file is read as binary and PUT to /api/files/<folder>/<filename>.
 * Reloads the vault file list when all uploads settle.
 */
export async function uploadFiles(fileList, targetFolder = '') {
  const uploads = Array.from(fileList).map(async (file) => {
    const prefix = targetFolder ? `${targetFolder}/` : ''
    const path = prefix + file.name
    const buf = await file.arrayBuffer()
    await api.putFile(path, new Uint8Array(buf))
  })
  await Promise.allSettled(uploads)
  await loadVault()
}

/** True if `path` is a journal file whose content is only the auto-generated heading. */
/** True if `path` is a journal entry that still holds only its auto-generated
 *  starting text (current template, or the pre-v0.0.14 `# MM-DD-YYYY` heading). */
function isBlankJournal(path, content) {
  const m = JOURNAL_PATH_RE.exec(path)
  if (!m) return false
  const [, , mm, dd, yyyy] = m
  const filename = `${mm}-${dd}-${yyyy}`
  const trimmed = content.trim()
  const template = journalTemplate(new Date(Number(yyyy), Number(mm) - 1, Number(dd))).trim()
  return trimmed === '' || trimmed === `# ${filename}` || trimmed === template
}

/** Create a new empty file at the given vault-relative path. */
export async function createFile(path) {
  // Ensure .md extension
  const fullPath = path.endsWith('.md') ? path : `${path}.md`
  await api.putFile(fullPath, '')
  await loadVault()
  await selectFile(fullPath)
}

/**
 * Recursively delete a folder and all its contents.
 * Clears the editor if the open file was inside the folder.
 */
export async function deleteFolder(folderPath) {
  const prefix = folderPath.endsWith('/') ? folderPath : `${folderPath}/`
  await api.deleteDir(folderPath)
  if (get(selectedPath)?.startsWith(prefix)) {
    selectedPath.set(null)
    fileContent.set('')
    savedContent.set('')
  }
  await loadVault()
}

/** Delete any file by path. Clears the editor if the deleted file was open. */
export async function deleteFile(path) {
  if (!path) return
  await api.deleteFile(path)
  if (get(selectedPath) === path) {
    selectedPath.set(null)
    fileContent.set('')
    savedContent.set('')
  }
  await loadVault()
}

/**
 * Rename a file or folder. The server rewrites wiki-links that pointed at the
 * moved note(s). If the open note moved (directly or inside a renamed folder)
 * it is re-opened at its new path; if its links were rewritten it is reloaded.
 * Returns the paths of notes whose links were updated.
 */
export async function renameItem(fromPath, toPath) {
  const open = get(selectedPath)
  // Save pending edits first so the server-side link rewrite sees them.
  if (open && get(isDirty)) await saveCurrentFile()
  const movedOpen = !!open && (open === fromPath || open.startsWith(fromPath + '/'))
  const newOpen = movedOpen ? toPath + open.slice(fromPath.length) : open

  const { updated_links_in: updated = [] } = await api.renameFile(fromPath, toPath)

  if (movedOpen) {
    selectedPath.set(null)
    fileContent.set('')
    savedContent.set('')
  }
  await loadVault()
  if (movedOpen) {
    const newFile = get(files).find(f => f.path === newOpen)
    if (newFile && !newFile.isDir) await selectFile(newOpen)
  } else if (open && updated.includes(open)) {
    await selectFile(open) // reload the rewritten links
  }
  return updated
}

// ── Paste / drop uploads ──────────────────────────────────────────────────────

/** Folder (at the vault root) where pasted and dropped files are stored. */
export const ASSETS_DIR = 'assets'

function pad(n) { return String(n).padStart(2, '0') }

/** A filesystem-friendly name for an uploaded file. Clipboard screenshots
 *  arrive as "image.png", so those get a timestamped name instead. */
function uploadName(file) {
  const ext = (file.name.match(/\.([A-Za-z0-9]+)$/)?.[1] ?? file.type.split('/')[1] ?? 'bin').toLowerCase()
  const stamp = () => {
    const d = new Date()
    return `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-` +
      `${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`
  }
  if (!file.name || /^image\.[a-z]+$/i.test(file.name)) return `pasted-${stamp()}.${ext}`
  // Spaces and unusual characters make markdown links fragile.
  const safe = file.name.replace(/\s+/g, '-').replace(/[^\w.\-]/g, '')
  // Nothing usable left (e.g. a name in a non-Latin script) or a name that
  // would be hidden (".png") or invalid (".."): use a timestamped name.
  if (!/^[\w-]/.test(safe)) return `file-${stamp()}.${ext}`
  return safe
}

/** First free path for `name` in the assets folder (adds -1, -2, … if taken). */
function freeAssetPath(name, taken) {
  const dot = name.lastIndexOf('.')
  const stem = dot > 0 ? name.slice(0, dot) : name
  const ext = dot > 0 ? name.slice(dot) : ''
  let candidate = `${ASSETS_DIR}/${name}`
  for (let i = 1; taken.has(candidate); i++) candidate = `${ASSETS_DIR}/${stem}-${i}${ext}`
  taken.add(candidate)
  return candidate
}

/** Path from the note's folder to `target` (both vault-relative). */
function relativeFromNote(notePath, target) {
  const depth = notePath.split('/').length - 1
  return '../'.repeat(depth) + target
}

/**
 * Upload pasted or dropped files to `assets/` and return the markdown to
 * insert into `notePath`: images are embedded, other files are linked.
 * Links are relative to the note so it stays portable to other editors.
 */
export async function uploadForNote(fileList, notePath) {
  const taken = new Set(get(files).map(f => f.path))
  const snippets = []
  for (const file of fileList) {
    const path = freeAssetPath(uploadName(file), taken)
    await api.putFile(path, new Uint8Array(await file.arrayBuffer()))
    const href = relativeFromNote(notePath, path)
    const label = path.split('/').pop().replace(/\.[^.]+$/, '')
    snippets.push(file.type.startsWith('image/') ? `![${label}](${href})` : `[${label}](${href})`)
  }
  await loadVault()
  return snippets.join('\n')
}

/** Delete a file. Clears the editor if the deleted file was open. */
export async function deleteCurrentFile() {
  const path = get(selectedPath)
  if (!path) return
  await api.deleteFile(path)
  selectedPath.set(null)
  fileContent.set('')
  savedContent.set('')
  await loadVault()
}

/**
 * Toggle the `pinned` frontmatter field on any markdown file.
 * Writes the updated content back to the server and refreshes the file list.
 * If the file is currently open in the editor, the editor content is updated too.
 */
export async function togglePin(path) {
  const content = await api.getFile(path)
  const toggled = togglePinFrontmatter(content)
  await api.putFile(path, toggled)
  if (get(selectedPath) === path) {
    fileContent.set(toggled)
    savedContent.set(toggled)
  }
  await loadVault()
}

/**
 * Toggle `pinned: true` in a note's YAML frontmatter.
 * - No frontmatter → prepends a minimal frontmatter block with pinned: true
 * - Has frontmatter, no pinned line → appends pinned: true inside the block
 * - Has pinned: true → removes the line (unpins)
 * - Has pinned: <other> → replaces with pinned: true
 */
function togglePinFrontmatter(content) {
  const FM_RE = /^---\r?\n([\s\S]*?)\r?\n---(\r?\n|$)/
  const match = FM_RE.exec(content)

  if (!match) {
    return `---\npinned: true\n---\n\n${content}`
  }

  const fmBlock = match[1]
  const after = content.slice(match[0].length)
  const lines = fmBlock.split('\n')
  const pinnedIdx = lines.findIndex(l => l.trim().startsWith('pinned:'))
  const isCurrentlyPinned = pinnedIdx >= 0 && lines[pinnedIdx].trim() === 'pinned: true'

  let newLines
  if (isCurrentlyPinned) {
    newLines = lines.filter((_, i) => i !== pinnedIdx)
  } else if (pinnedIdx >= 0) {
    newLines = lines.map((l, i) => i === pinnedIdx ? 'pinned: true' : l)
  } else {
    newLines = [...lines, 'pinned: true']
  }

  return `---\n${newLines.join('\n')}\n---\n${after}`
}

/** Save the current editor content to the server immediately. */
export async function saveCurrentFile() {
  const path = get(selectedPath)
  const content = get(fileContent)
  if (!path || !get(isDirty)) return
  saveStatus.set('saving')
  try {
    await api.putFile(path, content)
    savedContent.set(content)
    saveStatus.set('saved')
    loadVault() // refresh checksums in file list
    setTimeout(() => saveStatus.set('idle'), 2000)
  } catch (e) {
    console.error('Save failed', e)
    saveStatus.set('error')
    setTimeout(() => saveStatus.set('idle'), 3000)
  }
}

// ── Background polling ────────────────────────────────────────────────────────

let pollTimer = null

/**
 * Compare the server's file list against the local store.
 * - Updates the sidebar if any entries changed.
 * - Silently reloads the open file if its checksum changed and there are no
 *   unsaved edits.
 * - Sets remoteChangeAvailable if the open file changed while the editor is
 *   dirty (so the user can choose to reload or keep their edits).
 */
export async function pollVault() {
  try {
    const result = await api.listFiles()
    const newFiles = Array.isArray(result) ? result : []
    const current = get(files)

    const currentMap = new Map(current.map(f => [f.path, f.checksum]))
    const newMap = new Map(newFiles.map(f => [f.path, f.checksum]))

    // Cheap early exit — nothing changed at all.
    const listChanged =
      newFiles.length !== current.length ||
      newFiles.some(f => currentMap.get(f.path) !== f.checksum) ||
      current.some(f => !newMap.has(f.path))

    if (!listChanged) return

    files.set(newFiles)

    const openPath = get(selectedPath)
    if (!openPath) return

    const oldChecksum = currentMap.get(openPath)
    const newChecksum = newMap.get(openPath)

    // Open file unchanged — nothing more to do.
    if (oldChecksum === newChecksum) return

    if (newChecksum === undefined) {
      // File was deleted on the server — clear the editor.
      selectedPath.set(null)
      fileContent.set('')
      savedContent.set('')
      remoteChangeAvailable.set(false)
      return
    }

    if (get(isDirty)) {
      // Unsaved local changes conflict with the remote update — let the user decide.
      remoteChangeAvailable.set(true)
    } else {
      // No local changes — reload silently.
      await reloadIfUntouched(openPath)
    }
  } catch {
    // Network error or 401 — non-fatal, skip this poll cycle.
  }
}

/** Reload the open file from the server, discarding any unsaved local changes. */
export async function acceptRemoteChange() {
  const path = get(selectedPath)
  if (!path) return
  const text = await api.getFile(path)
  fileContent.set(text)
  savedContent.set(text)
  remoteChangeAvailable.set(false)
}

/** Start polling the vault every `intervalMs` milliseconds. */
export function startPolling(intervalMs = 10_000) {
  stopPolling()
  pollTimer = setInterval(pollVault, intervalMs)
}

/** Stop background polling. */
export function stopPolling() {
  if (pollTimer != null) {
    clearInterval(pollTimer)
    pollTimer = null
  }
}

// ── Open-file fast poll ───────────────────────────────────────────────────────

let openFilePollTimer = null

/**
 * Check only the currently open file against the server.
 * Uses the lightweight `/api/checksum/*path` endpoint — no full vault scan.
 * Updates the files store entry so the next full pollVault() sees it as fresh.
 */
/**
 * Replace the open note with the server's copy — but only if the user did not
 * switch notes or type while the request was in flight. Otherwise the late
 * response would silently overwrite their keystrokes; offer a reload instead.
 */
async function reloadIfUntouched(path) {
  const before = get(fileContent)
  const text = await api.getFile(path)
  if (get(selectedPath) !== path) return
  if (get(fileContent) !== before || get(isDirty)) {
    remoteChangeAvailable.set(true)
    return
  }
  fileContent.set(text)
  savedContent.set(text)
  remoteChangeAvailable.set(false)
}

export async function pollOpenFile() {
  const path = get(selectedPath)
  if (!path) return
  try {
    const { checksum: newChecksum, modified: newModified } = await api.fileChecksum(path)
    const current = get(files)
    const entry = current.find(f => f.path === path)
    if (!entry || entry.checksum === newChecksum) return

    // Update the store so the next full poll doesn't double-trigger.
    files.update(list =>
      list.map(f => (f.path === path ? { ...f, checksum: newChecksum, modified: newModified } : f))
    )

    if (get(isDirty)) {
      remoteChangeAvailable.set(true)
    } else {
      await reloadIfUntouched(path)
    }
  } catch {
    // Non-fatal.
  }
}

/** Start a fast per-open-file poll at `intervalMs` (default 2 s). */
export function startOpenFilePoll(intervalMs = 2_000) {
  stopOpenFilePoll()
  openFilePollTimer = setInterval(pollOpenFile, intervalMs)
}

/** Stop the open-file poll. */
export function stopOpenFilePoll() {
  if (openFilePollTimer != null) {
    clearInterval(openFilePollTimer)
    openFilePollTimer = null
  }
}

// ── Auto-save ─────────────────────────────────────────────────────────────────

let autoSaveTimer = null

/** Schedule an auto-save 1.5s after the last edit. */
export function scheduleAutoSave() {
  clearTimeout(autoSaveTimer)
  autoSaveTimer = setTimeout(saveCurrentFile, 1500)
}

// ── Tree builder ──────────────────────────────────────────────────────────────

function buildTree(files) {
  const root = []

  for (const file of [...files].sort((a, b) => a.path.localeCompare(b.path))) {
    const parts = file.path.split('/')
    let siblings = root

    for (let i = 0; i < parts.length; i++) {
      const name = parts[i]
      const path = parts.slice(0, i + 1).join('/')
      const isLast = i === parts.length - 1

      let node = siblings.find(n => n.name === name)
      if (!node) {
        const isDir = !isLast || !!file.isDir
        const pinned = isLast && !file.isDir ? !!file.pinned : false
        node = { name, path, isDir, pinned, children: isDir ? [] : undefined }
        siblings.push(node)
        // journal dir pinned first, then other dirs, then files — all alphabetical within group
        siblings.sort((a, b) => {
          if (a.isDir !== b.isDir) return a.isDir ? -1 : 1
          if (a.name === 'journal' && a.isDir) return -1
          if (b.name === 'journal' && b.isDir) return 1
          return a.name.localeCompare(b.name)
        })
      }
      if (!isLast) siblings = node.children
    }
  }

  return root
}
