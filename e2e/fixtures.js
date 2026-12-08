// @ts-check
import { test as base, expect } from '@playwright/test'

const API_KEY = process.env.E2E_API_KEY ?? 'test-key'
const API_KEY_STORAGE = 'hash-api-key'

/**
 * Authenticated test fixture — seeds localStorage with the API key so every
 * test starts already logged in and on the main editor view.
 */
export const test = base.extend({
  page: async ({ page }, use) => {
    // Inject API key before any navigation so the app boots logged in.
    await page.addInitScript(
      ({ key, value }) => localStorage.setItem(key, value),
      { key: API_KEY_STORAGE, value: API_KEY },
    )
    await use(page)
  },
})

export { expect } from '@playwright/test'

/**
 * Create a new note via Ctrl+N and wait until it is really the open note.
 *
 * "Editor is empty" is not a safe signal: the editor can already be empty
 * (e.g. today's journal was cleaned up by another test), and typing before
 * the new note finishes loading would be replaced by its (empty) content.
 * Instead wait for its tree row to be active and the editor to be editable
 * (the editor is read-only while a note loads).
 *
 * @param {import('@playwright/test').Page} page
 * @param {string} name  e.g. "e2e-thing-123.md"
 */
export async function openFreshNote(page, name) {
  await page.keyboard.press('Control+n')
  const modal = page.getByRole('dialog', { name: 'New note' })
  await modal.locator('input[placeholder="note.md"]').fill(name)
  await modal.getByRole('button', { name: 'Create' }).click()
  const base = name.replace(/\.md$/, '')
  await page.locator('.file-row-wrap.active', { hasText: base }).waitFor({ timeout: 8_000 })
  const editor = page.locator('textarea.raw')
  await expect(editor).toBeEditable({ timeout: 8_000 })
  await expect(editor).toHaveValue('')
  return name
}
