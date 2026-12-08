<script>
  // "Linked mentions": notes whose wiki-links point at the open note.
  // Shown under the preview. Refreshes when the open note changes and
  // whenever the vault file list changes (another note may have gained or
  // lost a link).
  import { createEventDispatcher, onDestroy } from 'svelte'
  import { api } from '../api.js'
  import { files } from '../../stores/vault.js'

  export let path = null

  const dispatch = createEventDispatcher()
  let links = []
  let open = true
  let timer = null
  let requestId = 0

  async function load(p) {
    const id = ++requestId
    if (!p || !p.endsWith('.md')) {
      links = []
      return
    }
    try {
      const res = await api.backlinks(p)
      if (id === requestId) links = res.backlinks ?? []
    } catch {
      if (id === requestId) links = []
    }
  }

  // Reload immediately on note change; debounce reloads from vault polling.
  $: load(path)
  $: $files, schedule()

  function schedule() {
    clearTimeout(timer)
    timer = setTimeout(() => load(path), 400)
  }

  onDestroy(() => clearTimeout(timer))

  function name(p) {
    return p.split('/').pop().replace(/\.md$/, '')
  }

  function folder(p) {
    const i = p.lastIndexOf('/')
    return i > 0 ? p.slice(0, i) : ''
  }
</script>

{#if path?.endsWith('.md')}
  <section class="backlinks" aria-label="Linked mentions">
    <button class="header" on:click={() => (open = !open)} aria-expanded={open}>
      <span class="arrow" class:open>›</span>
      Linked mentions
      <span class="count">{links.length}</span>
    </button>
    {#if open}
      {#if links.length === 0}
        <p class="empty">No other notes link here yet. Link to this note with <code>[[{name(path)}]]</code>.</p>
      {:else}
        <ul>
          {#each links as link (link.source)}
            <li>
              <button class="source" on:click={() => dispatch('open', link.source)} title={link.source}>
                <span class="name">{name(link.source)}</span>
                {#if folder(link.source)}<span class="folder">{folder(link.source)}</span>{/if}
              </button>
              {#each link.contexts as line}
                <p class="context">{line}</p>
              {/each}
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .backlinks {
    margin: 2rem auto 1rem;
    max-width: 760px;
    padding: 0.75rem 1.5rem 0;
    border-top: 1px solid var(--color-border);
    font-size: 0.85rem;
  }

  .header {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    background: none;
    border: none;
    color: var(--color-text-muted);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
    padding: 0.25rem 0;
  }

  .arrow {
    display: inline-block;
    transition: transform 0.15s;
  }
  .arrow.open {
    transform: rotate(90deg);
  }

  .count {
    font-weight: 400;
    font-size: 0.75rem;
    padding: 0 0.4rem;
    border-radius: 8px;
    background: var(--color-border);
  }

  .empty {
    color: var(--color-text-muted);
    margin: 0.5rem 0;
  }

  ul {
    list-style: none;
    padding: 0;
    margin: 0.5rem 0;
  }

  li {
    padding: 0.4rem 0;
  }

  .source {
    display: flex;
    align-items: baseline;
    gap: 0.5rem;
    background: none;
    border: none;
    padding: 0;
    cursor: pointer;
    font: inherit;
    color: var(--color-accent);
    text-align: left;
  }
  .source:hover .name {
    text-decoration: underline;
  }

  .folder {
    color: var(--color-text-muted);
    font-size: 0.75rem;
  }

  .context {
    margin: 0.15rem 0 0 0;
    color: var(--color-text-muted);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
