// @ts-check
// v0.0.14: trash, note history, backlinks, rename link updates, quick
// switcher, paste-to-upload, and the health endpoint.
import { test, expect, openFreshNote } from '../fixtures.js'

const API_KEY = process.env.E2E_API_KEY ?? 'test-key'

/** Replace the editor text and save, waiting for the server to accept it. */
async function writeAndSave(page, text) {
  await page.locator('textarea.raw').fill(text)
  const saved = page.waitForResponse(r => r.request().method() === 'PUT' && r.url().includes('/api/files/'))
  await page.keyboard.press('Control+s')
  expect((await saved).status()).toBe(204)
}

/** Create a note with content through the API (faster than the UI). */
async function putNote(request, path, text) {
  const res = await request.put(`/api/files/${path.split('/').map(encodeURIComponent).join('/')}`, {
    headers: { Authorization: `Bearer ${API_KEY}` },
    data: text,
  })
  expect(res.status()).toBe(204)
}

async function openWithSwitcher(page, name) {
  await page.keyboard.press('Control+p')
  const switcher = page.getByRole('dialog', { name: 'Quick switcher' })
  await expect(switcher).toBeVisible()
  await switcher.locator('input').fill(name)
  await expect(switcher.locator('[role="option"]').first()).toContainText(name)
  await page.keyboard.press('Enter')
  await expect(switcher).not.toBeVisible()
}

test.describe('v0.0.14 features', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })
  })

  test('deleted notes go to the trash and can be restored', async ({ page }) => {
    const name = `e2e-trash-${Date.now()}.md`
    await openFreshNote(page, name)
    await writeAndSave(page, 'keep me safe')

    const base = name.replace(/\.md$/, '')
    const row = page.locator(`.file-row-wrap:has-text("${base}")`)
    page.once('dialog', dialog => {
      expect(dialog.message()).toContain('trash')
      dialog.accept()
    })
    await row.locator('button[title="Delete file"]').dispatchEvent('click')
    await expect(row).not.toBeVisible()

    await page.getByRole('button', { name: 'Trash', exact: true }).click()
    const panel = page.getByRole('dialog', { name: 'Trash' })
    const item = panel.locator('.trash-item', { hasText: name })
    await expect(item).toBeVisible()
    await item.getByRole('button', { name: 'Restore' }).click()

    // Restoring re-opens the note with its content.
    await expect(item).not.toBeVisible()
    await page.keyboard.press('Escape')
    await expect(row).toBeVisible()
    await expect(page.locator('textarea.raw')).toHaveValue('keep me safe')
  })

  test('history keeps the previous version and restores it', async ({ page }) => {
    const name = `e2e-history-${Date.now()}.md`
    await openFreshNote(page, name)
    await writeAndSave(page, 'first draft')
    await writeAndSave(page, 'second draft')

    await page.locator('.editor-mode-float button[title^="History"]').click()
    const panel = page.getByRole('dialog', { name: 'Note history' })
    await expect(panel.locator('.version')).toHaveCount(1)
    await expect(panel.locator('pre.text')).toContainText('first draft')
    await panel.getByRole('button', { name: 'Restore this version' }).click()

    await expect(panel).not.toBeVisible()
    await expect(page.locator('textarea.raw')).toHaveValue('first draft')
  })

  test('backlinks list linking notes and open them', async ({ page, request }) => {
    const stamp = Date.now()
    const target = `e2e-target-${stamp}`
    const source = `e2e-source-${stamp}`
    await putNote(request, `${target}.md`, `# Target`)
    await putNote(request, `${source}.md`, `I depend on [[${target}]] a lot.`)
    await page.reload()
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })

    await openWithSwitcher(page, target)
    await page.locator('.editor-mode-float button[title="Split"]').click()
    const backlinks = page.getByRole('region', { name: 'Linked mentions' })
    await expect(backlinks.locator('.count')).toHaveText('1')
    await expect(backlinks).toContainText(`I depend on [[${target}]] a lot.`)
    await backlinks.getByRole('button', { name: source }).click()
    await expect(page.locator('textarea.raw')).toHaveValue(`I depend on [[${target}]] a lot.`)
  })

  test('renaming a note updates links that point to it', async ({ page, request }) => {
    const stamp = Date.now()
    const target = `e2e-ren-target-${stamp}`
    const source = `e2e-ren-source-${stamp}`
    await putNote(request, `${target}.md`, `# Target`)
    await putNote(request, `${source}.md`, `See [[${target}|the target]].`)
    await page.reload()
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })

    const row = page.locator(`.file-row-wrap:has-text("${target}")`)
    await row.locator('button[title="Rename"]').dispatchEvent('click')
    const input = page.locator('.rename-input')
    await input.fill(`${target}-renamed`)
    const renamed = page.waitForResponse(r => r.url().includes('/api/files/rename'))
    await input.press('Enter')
    expect((await renamed).status()).toBe(200)

    await openWithSwitcher(page, source)
    await expect(page.locator('textarea.raw')).toHaveValue(`See [[${target}-renamed|the target]].`)
  })

  test('Ctrl+P quick switcher opens a note by fuzzy name', async ({ page, request }) => {
    const name = `e2e-quickswitch-${Date.now()}`
    await putNote(request, `deep/folder/${name}.md`, 'found me')
    await page.reload()
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })

    await page.keyboard.press('Control+p')
    const switcher = page.getByRole('dialog', { name: 'Quick switcher' })
    // Subsequence match: letters in order, not contiguous.
    await switcher.locator('input').fill(name.replace(/-/g, ''))
    await expect(switcher.locator('[role="option"][aria-selected="true"]')).toContainText(name)
    await page.keyboard.press('Enter')
    await expect(page.locator('textarea.raw')).toHaveValue('found me')

    await page.keyboard.press('Control+p')
    await page.keyboard.press('Escape')
    await expect(switcher).not.toBeVisible()
  })

  test('pasting an image uploads it to assets/ and inserts a relative link', async ({ page, request }) => {
    const name = `e2e-paste-${Date.now()}.md`
    await openFreshNote(page, name)
    const textarea = page.locator('textarea.raw')
    await textarea.focus()

    // Simulate a clipboard screenshot (a 1×1 PNG named "image.png").
    await textarea.evaluate((el) => {
      const png = Uint8Array.from(atob(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='
      ), c => c.charCodeAt(0))
      const data = new DataTransfer()
      data.items.add(new File([png], 'image.png', { type: 'image/png' }))
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }))
    })

    await expect(textarea).toHaveValue(/^!\[pasted-\d{8}-\d{6}\]\(assets\/pasted-\d{8}-\d{6}\.png\)$/)
    const path = (await textarea.inputValue()).match(/\((assets\/[^)]+)\)/)[1]
    const res = await request.get(`/api/files/${path}`, { headers: { Authorization: `Bearer ${API_KEY}` } })
    expect(res.status()).toBe(200)

    // The preview renders it through the authenticated asset endpoint.
    await page.locator('.editor-mode-float button[title="Split"]').click()
    await expect(page.locator(`.viewer img[src*="/api/vault-asset/${path}"]`)).toBeVisible()
  })

  test('health endpoint is public', async ({ request }) => {
    const res = await request.get('/api/health')
    expect(res.status()).toBe(200)
    expect((await res.json()).status).toBe('ok')
  })
})

test.describe('Daily journal', () => {
  test('a new daily entry gets a readable title and default tags', async ({ page }) => {
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })
    // Other tests may clean up today's blank entry at any moment, so retry
    // opening it until the template is shown.
    await expect(async () => {
      await page.getByRole('button', { name: "Today's journal" }).click()
      await expect(page.locator('textarea.raw')).toHaveValue(
        /^---\ntitle: "[A-Z][a-z]+day, [A-Z][a-z]+ \d{1,2}, \d{4}"\ntags: \[journal, (\d{4}), \1-\d{2}\]\n---\n\n# [A-Z][a-z]+day, /,
        { timeout: 2_000 },
      )
    }).toPass({ timeout: 20_000 })
  })
})

test.describe('App updates and caching', () => {
  test('server sends explicit cache rules for the frontend', async ({ page, request }) => {
    // Fixed-name files must be revalidated so a new release shows up at once.
    for (const path of ['/', '/sw.js', '/manifest.webmanifest']) {
      const res = await request.get(path)
      expect(res.status(), path).toBe(200)
      expect(res.headers()['cache-control'], path).toBe('no-cache')
    }
    // Fingerprinted build files can be kept forever.
    const assets = []
    page.on('response', r => { if (new URL(r.url()).pathname.startsWith('/assets/')) assets.push(r.url()) })
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })
    expect(assets.length).toBeGreaterThan(0)
    const res = await request.get(assets[0])
    expect(res.headers()['cache-control']).toBe('public, max-age=31536000, immutable')
  })

  test('warns when the server runs an older version than the page', async ({ page }) => {
    await page.route('**/api/version', route => route.fulfill({
      json: { current: '0.0.1', latest: null, update_available: false, release_url: null },
    }))
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })
    await expect(page.locator('.server-behind')).toHaveText('Server is still on v0.0.1')
  })

  test('no version notices when page and server match', async ({ page }) => {
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })
    await expect(page.locator('.app-version')).toBeVisible()
    await expect(page.locator('.sidebar-notices')).toHaveCount(0)
  })
})
