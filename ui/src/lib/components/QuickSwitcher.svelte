<script>
  // Ctrl/Cmd+P quick switcher: fuzzy-find any note or file by name and open it.
  // Matching runs in the browser over the already-loaded file list.
  import { createEventDispatcher, tick } from 'svelte'
  import { files } from '../../stores/vault.js'

  export let show = false

  const dispatch = createEventDispatcher()
  const MAX_RESULTS = 30

  let query = ''
  let selected = 0
  let input
  let listEl

  /**
   * Score how well `query` matches `text` as a subsequence (case-insensitive).
   * Higher is better; null means no match. Consecutive letters, matches at the
   * start of a word, and matches in the file name (not the folder) score more.
   */
  function fuzzyScore(query, text, nameStart) {
    const q = query.toLowerCase()
    const t = text.toLowerCase()
    let score = 0
    let ti = 0
    let prev = -2
    for (const ch of q) {
      if (ch === ' ') continue
      const found = t.indexOf(ch, ti)
      if (found === -1) return null
      score += 1
      if (found === prev + 1) score += 5                       // consecutive
      if (found === 0 || '/ -_.'.includes(t[found - 1])) score += 3 // word start
      if (found >= nameStart) score += 2                       // in file name
      prev = found
      ti = found + 1
    }
    return score - text.length * 0.01 // prefer shorter paths on ties
  }

  $: results = rank(query, $files)

  function rank(q, list) {
    const candidates = list.filter(f => !f.isDir)
    if (!q.trim()) {
      // No query: most recently modified first.
      return [...candidates].sort((a, b) => (b.modified ?? 0) - (a.modified ?? 0)).slice(0, MAX_RESULTS)
    }
    return candidates
      .map(f => ({ f, s: fuzzyScore(q, f.path, f.path.lastIndexOf('/') + 1) }))
      .filter(x => x.s !== null)
      .sort((a, b) => b.s - a.s)
      .slice(0, MAX_RESULTS)
      .map(x => x.f)
  }

  $: if (results) selected = Math.min(selected, Math.max(results.length - 1, 0))

  $: if (show) {
    query = ''
    selected = 0
    tick().then(() => input?.focus())
  }

  function close() {
    show = false
  }

  function choose(path) {
    if (!path) return
    dispatch('select', path)
    close()
  }

  async function onKeydown(e) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      selected = Math.min(selected + 1, results.length - 1)
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      selected = Math.max(selected - 1, 0)
    } else if (e.key === 'Enter') {
      e.preventDefault()
      choose(results[selected]?.path)
      return
    } else if (e.key === 'Escape') {
      e.preventDefault()
      close()
      return
    } else {
      return
    }
    await tick()
    listEl?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
  }

  function display(path) {
    const name = path.split('/').pop()
    return { name: name.replace(/\.md$/, ''), folder: path.slice(0, -name.length - 1) }
  }
</script>

{#if show}
  <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
  <div class="overlay" on:click|self={close}>
    <div class="switcher" role="dialog" aria-modal="true" aria-label="Quick switcher">
      <input
        bind:this={input}
        bind:value={query}
        on:keydown={onKeydown}
        placeholder="Jump to a note…"
        autocomplete="off"
        spellcheck="false"
        role="combobox"
        aria-expanded="true"
        aria-controls="quick-switcher-results"
      />
      <ul id="quick-switcher-results" role="listbox" bind:this={listEl}>
        {#each results as file, i (file.path)}
          {@const d = display(file.path)}
          <!-- svelte-ignore a11y-click-events-have-key-events -->
          <li
            role="option"
            aria-selected={i === selected}
            class:selected={i === selected}
            on:mousemove={() => (selected = i)}
            on:click={() => choose(file.path)}
            title={file.path}
          >
            <span class="name">{d.name}</span>
            {#if d.folder}<span class="folder">{d.folder}</span>{/if}
          </li>
        {:else}
          <li class="none">No matching files</li>
        {/each}
      </ul>
      <p class="hint">↑↓ to move · Enter to open · Esc to close</p>
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.45);
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 12vh;
    z-index: 300;
  }

  .switcher {
    width: min(560px, 92vw);
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.3);
    overflow: hidden;
  }

  input {
    width: 100%;
    box-sizing: border-box;
    padding: 0.8rem 1rem;
    border: none;
    border-bottom: 1px solid var(--color-border);
    background: transparent;
    color: var(--color-text);
    font-size: 1rem;
    outline: none;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0.25rem 0;
    max-height: 50vh;
    overflow-y: auto;
  }

  li {
    display: flex;
    align-items: baseline;
    gap: 0.6rem;
    padding: 0.45rem 1rem;
    cursor: pointer;
    font-size: 0.9rem;
  }

  li.selected {
    background: var(--color-border);
  }

  li.selected .name {
    color: var(--color-accent);
  }

  .folder {
    color: var(--color-text-muted);
    font-size: 0.78rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .none {
    color: var(--color-text-muted);
    cursor: default;
  }

  .hint {
    margin: 0;
    padding: 0.4rem 1rem;
    border-top: 1px solid var(--color-border);
    color: var(--color-text-muted);
    font-size: 0.72rem;
  }
</style>
