// @ts-check
import { test, expect, openFreshNote } from '../fixtures.js'

test.describe('Search', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/')
    await expect(page.locator('textarea.raw')).toBeVisible({ timeout: 12_000 })

    // Create a note with known searchable content
    await openFreshNote(page, `e2e-search-${Date.now()}.md`)
    await page.locator('textarea.raw').fill('uniquesearchterm xyz content')
    await page.keyboard.press('Control+s')
    await page.waitForTimeout(500)
  })

  async function openSearch(page) {
    await page.locator('input[type="search"]').click()
  }

  test('search field is present in the sidebar', async ({ page }) => {
    await expect(page.locator('input[type="search"]')).toBeVisible()
  })

  test('typing a query returns results', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('uniquesearchterm')
    await expect(page.locator('.result-path').first()).toBeVisible({ timeout: 3_000 })
  })

  test('each result shows a file path and snippet', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('uniquesearchterm')
    const firstResult = page.locator('ul.results li').first()
    await expect(firstResult.locator('.result-path')).toBeVisible({ timeout: 3_000 })
    await expect(firstResult.locator('.result-snippet')).toBeVisible()
  })

  test('clicking a result opens the file', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('uniquesearchterm')
    const firstResult = page.locator('ul.results li').first()
    await firstResult.click()
    await expect(page.locator('textarea.raw')).toHaveValue(/uniquesearchterm/)
  })

  test('empty query returns no results', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('')
    await expect(page.locator('ul.results li')).toHaveCount(0)
  })

  test('query with no matches shows an empty results list', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('zzznomatchxyz99999')
    await page.waitForTimeout(500)
    await expect(page.locator('ul.results li')).toHaveCount(0)
  })

  test('search is case-insensitive', async ({ page }) => {
    await openSearch(page)
    await page.locator('input[type="search"]').fill('UNIQUESEARCHTERM')
    await expect(page.locator('.result-path').first()).toBeVisible({ timeout: 3_000 })
  })
})
