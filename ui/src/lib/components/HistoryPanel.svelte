<script>
  // Note history: earlier versions of the open note, with a diff against the
  // current text and a one-click restore.
  import { createEventDispatcher, onMount } from 'svelte'
  import { api } from '../api.js'
  import { diffLines } from '../diff.js'
  import { fileContent, isDirty, saveCurrentFile, selectFile } from '../../stores/vault.js'

  export let path

  const dispatch = createEventDispatcher()

  let versions = []
  let loading = true
  let error = ''
  let selectedId = null
  let versionText = ''
  let busy = false
  let showDiff = true

  onMount(async () => {
    // Save pending edits so "current" in the diff is what the server has.
    if ($isDirty) await saveCurrentFile()
    try {
      versions = (await api.listHistory(path)).versions ?? []
      if (versions.length) await pick(versions[0].id)
    } catch (e) {
      error = `Could not load history: ${e.message}`
    } finally {
      loading = false
    }
  })

  async function pick(id) {
    selectedId = id
    try {
      versionText = await api.getVersion(path, id)
    } catch (e) {
      error = e.message
    }
  }

  // Restoring turns the current text into the version: '-' lines go away,
  // '+' lines come back.
  $: diff = showDiff && selectedId ? diffLines($fileContent, versionText) : null
  $: changed = diff ? diff.filter(d => d.type !== 'same').length : 0

  async function restore() {
    busy = true
    try {
      await api.restoreVersion(path, selectedId)
      await selectFile(path) // reload the restored content
      dispatch('close')
    } catch (e) {
      error = `Restore failed: ${e.message}`
    } finally {
      busy = false
    }
  }

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, {
      month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit',
    })
  }

  function ago(ms) {
    const mins = Math.round((Date.now() - ms) / 60000)
    if (mins < 1) return 'just now'
    if (mins < 60) return `${mins} min ago`
    const hours = Math.round(mins / 60)
    if (hours < 24) return `${hours} h ago`
    return `${Math.round(hours / 24)} d ago`
  }

  function onKeydown(e) {
    if (e.key === 'Escape') dispatch('close')
  }
</script>

<svelte:window on:keydown={onKeydown} />

<!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
<div class="overlay" on:click|self={() => dispatch('close')}>
  <div class="panel" role="dialog" aria-modal="true" aria-label="Note history">
    <header>
      <h2>History <span class="path">{path.split('/').pop().replace(/\.md$/, '')}</span></h2>
      <button class="close" on:click={() => dispatch('close')} title="Close">✕</button>
    </header>

    {#if error}<p class="error">{error}</p>{/if}

    {#if loading}
      <p class="muted">Loading…</p>
    {:else if versions.length === 0}
      <p class="muted">
        No earlier versions yet. A version is saved at the start of each editing
        session, and whenever another device or a rename changes this note.
      </p>
    {:else}
      <div class="body">
        <ul class="versions">
          {#each versions as v (v.id)}
            <li>
              <button class="version" class:active={v.id === selectedId} on:click={() => pick(v.id)}>
                <span>{when(v.id)}</span>
                <span class="muted small">{ago(v.id)}</span>
              </button>
            </li>
          {/each}
        </ul>
        <div class="preview">
          <div class="toolbar">
            <label class="small">
              <input type="checkbox" bind:checked={showDiff} /> Compare with current
            </label>
            {#if diff}
              <span class="muted small">{changed === 0 ? 'Same as current' : `${changed} line(s) differ`}</span>
            {/if}
            <button class="restore" disabled={busy || !selectedId} on:click={restore}>Restore this version</button>
          </div>
          <pre class="text">{#if diff}{#each diff as line}<span class="line {line.type}">{line.type === 'add' ? '+ ' : line.type === 'del' ? '- ' : '  '}{line.text}
</span>{/each}{:else}{versionText}{/if}</pre>
        </div>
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
    width: min(960px, 96vw);
    height: min(640px, 88vh);
    display: flex;
    flex-direction: column;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.3);
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 0.5rem;
  }

  h2 {
    font-size: 1.1rem;
    margin: 0;
  }

  .path {
    color: var(--color-text-muted);
    font-weight: 400;
    margin-left: 0.4rem;
  }

  .close {
    background: none;
    border: none;
    color: var(--color-text-muted);
    cursor: pointer;
    font-size: 1rem;
  }

  .body {
    display: flex;
    gap: 1rem;
    flex: 1;
    min-height: 0;
  }

  .versions {
    list-style: none;
    margin: 0;
    padding: 0;
    width: 190px;
    flex-shrink: 0;
    overflow-y: auto;
    border-right: 1px solid var(--color-border);
  }

  .version {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 100%;
    padding: 0.45rem 0.6rem;
    background: none;
    border: none;
    border-radius: 6px;
    color: var(--color-text);
    font: inherit;
    font-size: 0.85rem;
    cursor: pointer;
    text-align: left;
  }

  .version.active {
    background: var(--color-border);
  }

  .preview {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 0.5rem;
  }

  .toolbar .restore {
    margin-left: auto;
    padding: 0.4rem 0.9rem;
    border-radius: 6px;
    border: none;
    background: var(--color-accent);
    color: #000;
    font-weight: 500;
    cursor: pointer;
  }

  .restore:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .text {
    flex: 1;
    overflow: auto;
    margin: 0;
    padding: 0.75rem;
    background: var(--color-bg);
    border: 1px solid var(--color-border);
    border-radius: 6px;
    font-size: 0.8rem;
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .line.add {
    background: rgba(74, 222, 128, 0.15);
  }

  .line.del {
    background: rgba(248, 113, 113, 0.15);
    text-decoration: line-through;
    text-decoration-color: rgba(248, 113, 113, 0.6);
  }

  .muted {
    color: var(--color-text-muted);
    font-size: 0.85rem;
  }

  .small {
    font-size: 0.75rem;
  }

  .error {
    color: #f87171;
    font-size: 0.82rem;
  }
</style>
