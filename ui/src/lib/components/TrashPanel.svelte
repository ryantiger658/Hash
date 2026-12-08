<script>
  // Trash: deleted files and folders, restorable until they expire.
  import { createEventDispatcher, onMount } from 'svelte'
  import { api } from '../api.js'
  import { loadVault } from '../../stores/vault.js'

  const dispatch = createEventDispatcher()

  let items = []
  let retentionDays = 30
  let loading = true
  let error = ''
  let busy = false

  async function refresh() {
    try {
      const res = await api.listTrash()
      items = res.items ?? []
      retentionDays = res.retention_days ?? 30
      error = ''
    } catch (e) {
      error = `Could not load trash: ${e.message}`
    } finally {
      loading = false
    }
  }

  onMount(refresh)

  async function act(fn) {
    busy = true
    try {
      await fn()
      await refresh()
      await loadVault()
    } catch (e) {
      error = e.message
    } finally {
      busy = false
    }
  }

  function restore(item) {
    act(async () => {
      const { restored_path } = await api.restoreTrash(item.id)
      if (!item.is_dir) dispatch('restored', restored_path)
    })
  }

  function deleteForever(item) {
    if (!confirm(`Permanently delete "${item.original_path}"? This cannot be undone.`)) return
    act(() => api.deleteTrashItem(item.id))
  }

  function emptyAll() {
    if (!confirm(`Permanently delete all ${items.length} item(s) in the trash? This cannot be undone.`)) return
    act(() => api.emptyTrash())
  }

  function ago(unixSecs) {
    const mins = Math.round((Date.now() / 1000 - unixSecs) / 60)
    if (mins < 1) return 'just now'
    if (mins < 60) return `${mins} min ago`
    const hours = Math.round(mins / 60)
    if (hours < 24) return `${hours} h ago`
    return `${Math.round(hours / 24)} d ago`
  }

  function size(bytes) {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`
  }

  function onKeydown(e) {
    if (e.key === 'Escape') dispatch('close')
  }
</script>

<svelte:window on:keydown={onKeydown} />

<!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
<div class="overlay" on:click|self={() => dispatch('close')}>
  <div class="panel" role="dialog" aria-modal="true" aria-label="Trash">
    <header>
      <h2>Trash</h2>
      <button class="close" on:click={() => dispatch('close')} title="Close">✕</button>
    </header>
    <p class="hint">
      {#if retentionDays > 0}
        Items are permanently deleted {retentionDays} days after they were trashed.
      {:else}
        Items stay here until you delete them.
      {/if}
    </p>

    {#if error}<p class="error">{error}</p>{/if}

    {#if loading}
      <p class="muted">Loading…</p>
    {:else if items.length === 0}
      <p class="muted">The trash is empty.</p>
    {:else}
      <ul>
        {#each items as item (item.id)}
          <li class="trash-item">
            <div class="info">
              <span class="path" title={item.original_path}>
                {item.is_dir ? '📁 ' : ''}{item.original_path}
              </span>
              <span class="meta">{ago(item.deleted_at)} · {size(item.size)}</span>
            </div>
            <button class="restore" disabled={busy} on:click={() => restore(item)}>Restore</button>
            <button class="danger" disabled={busy} on:click={() => deleteForever(item)} title="Delete forever">✕</button>
          </li>
        {/each}
      </ul>
      <div class="footer">
        <button class="danger wide" disabled={busy} on:click={emptyAll}>Empty trash</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.5);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 200;
  }

  .panel {
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 10px;
    padding: 1.25rem 1.5rem;
    width: min(560px, 94vw);
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.3);
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  h2 {
    font-size: 1.1rem;
    margin: 0;
  }

  .close {
    background: none;
    border: none;
    color: var(--color-text-muted);
    cursor: pointer;
    font-size: 1rem;
  }

  .hint,
  .muted {
    color: var(--color-text-muted);
    font-size: 0.8rem;
  }

  .error {
    color: #f87171;
    font-size: 0.82rem;
  }

  ul {
    list-style: none;
    padding: 0;
    margin: 0.5rem 0;
    overflow-y: auto;
  }

  li {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.5rem 0;
    border-bottom: 1px solid var(--color-border);
  }

  .info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .path {
    font-size: 0.875rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta {
    font-size: 0.72rem;
    color: var(--color-text-muted);
  }

  button.restore,
  button.danger {
    padding: 0.3rem 0.7rem;
    border-radius: 6px;
    border: 1px solid var(--color-border);
    background: var(--color-bg);
    color: var(--color-text);
    font-size: 0.8rem;
    cursor: pointer;
  }

  button.restore {
    border-color: var(--color-accent);
  }

  button.danger:hover {
    color: #f87171;
    border-color: #f87171;
  }

  button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .footer {
    display: flex;
    justify-content: flex-end;
    padding-top: 0.75rem;
  }
</style>
