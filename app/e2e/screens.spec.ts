import { expect, test, type Page } from '@playwright/test';

// Screenshots of the Pre-processing tab for review (docs/UI.md §8), with the example image and a
// photo of the benchmark corpus. Runs only when SCREENSHOTS_DIR is set, on Chromium:
//   SCREENSHOTS_DIR=DIR SCREENSHOTS_PREFIX=after pnpm test:e2e screens --project chromium
const dir = process.env.SCREENSHOTS_DIR;
const prefix = process.env.SCREENSHOTS_PREFIX ?? 'ui';
const PHOTO = '../testdata/corpus/photos/old-door-chania.jpg';

test.use({ viewport: { width: 1280, height: 1000 } });

async function shot(page: Page, name: string) {
  // (Let the maps and the summary of the step settle.)
  for (const tab of await page.locator('[data-tab]').all())
    await expect(tab).toHaveAttribute('aria-busy', 'false', { timeout: 30_000 });
  await page.waitForTimeout(800);
  await page.screenshot({ path: `${dir}/${prefix}-${name}.png` });
}

async function openSection(page: Page, id: string) {
  const header = page.locator(`[data-filter="${id}"] button[aria-expanded]`).first();
  if ((await header.getAttribute('aria-expanded')) !== 'true') await header.click();
}

async function tour(page: Page, name: string) {
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 60_000 });
  await page.getByRole('tab', { name: 'Pre-processing' }).click();
  await shot(page, `${name}-tab`);
  for (const id of ['input', 'noise', 'cleanup']) {
    await openSection(page, id);
    await shot(page, `${name}-${id}`);
  }
  // The other step tabs, when they follow the same layout (round 2).
  await page.getByRole('tab', { name: 'Guide detection' }).click();
  if ((await page.locator('[data-tab="detection"] [data-accordion-trigger]').count()) > 0) {
    await shot(page, `${name}-detection`);
    await openSection(page, 'edges');
    await shot(page, `${name}-detection-edges`);
    await page.getByRole('tab', { name: 'Refinement' }).click();
    await shot(page, `${name}-refinement`);
    for (const id of ['corners', 'geometry', 'shapes']) {
      await openSection(page, id);
      await shot(page, `${name}-refinement-${id}`);
    }
  }
}

test('Pre-processing screenshots', async ({ page, browserName }) => {
  test.skip(!dir || browserName !== 'chromium', 'screenshots for review only');
  test.setTimeout(180_000);
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await tour(page, 'example');

  await page.getByRole('tab', { name: 'Simple' }).click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('button', { name: /^Open/ }).first().click();
  await (await chooser).setFiles(PHOTO);
  await tour(page, 'photo');

  // The same section with every Technical details fold open (the global switch).
  const technical = page.getByRole('switch', { name: 'Show technical details' });
  if ((await technical.count()) > 0) {
    await technical.click();
    await shot(page, 'photo-cleanup-technical');
    await technical.click();
  }
});
