import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

// The preparation chain (docs/UI.md §9.3): the raster tabs show the prepared image, Image size
// offers a voluntary reduction, the JPEG noise tolerance comes first in Edges.

/** Saves a screenshot for review when `SCREENSHOTS_DIR` is set. */
async function shot(page: Page, name: string) {
  const dir = process.env.SCREENSHOTS_DIR;
  if (!dir) return;
  await page.waitForTimeout(800);
  await expect(page.locator('[data-busy]')).toHaveCount(0, { timeout: 60_000 });
  await page.screenshot({ path: `${dir}/preparation-${name}.png` });
}

async function expert(page: Page, tab: string) {
  await page.getByRole('tab', { name: 'Expert', exact: true }).first().click();
  await page.locator('[data-expert-tabs]').getByRole('tab', { name: tab, exact: true }).click();
}

async function openSection(page: Page, id: string) {
  const section = page.locator(`[data-filter="${id}"]`);
  if ((await section.getAttribute('data-selected')) !== 'true')
    await section.locator('[data-accordion-trigger]').click();
  await expect(section).toHaveAttribute('data-selected', 'true');
}

const size = (page: Page, label: string) => page.locator('[data-size-choices]').getByRole('radio', { name: label });

test('the raster tabs show the prepared image; small images keep their size', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });

  // Preparation, every section closed: the prepared image, not the original.
  await expert(page, 'Preparation');
  await expect(page.locator('[data-layer="cleaned"]')).toBeVisible({ timeout: 15_000 });
  await shot(page, 'example-base');
  // Image size: the image as analyzed; the example (320 × 200) cannot be reduced below 256 × 256.
  await openSection(page, 'downscale');
  await expect(page.locator('[data-layer="analyzed"]')).toBeVisible({ timeout: 15_000 });
  await expect(size(page, 'Automatic')).toBeChecked();
  await expect(size(page, 'Full size')).toBeEnabled();
  for (const ratio of ['3/4', '1/2', '1/3', '1/4']) await expect(size(page, ratio)).toBeDisabled();
  await shot(page, 'example-size');

  // Edges: the JPEG noise tolerance first; the prepared image under the closed sections.
  await expert(page, 'Edges');
  const sections = page.locator('[data-filter]');
  await expect
    .poll(() => sections.evaluateAll((els) => els.map((e) => e.getAttribute('data-filter'))))
    .toEqual(['thresholds', 'edges', 'busy']);
  await expect(page.locator('[data-filter="thresholds"]')).toContainText('JPEG noise tolerance');
  await expect(page.locator('[data-layer="cleaned"]')).toBeVisible({ timeout: 15_000 });
  await shot(page, 'example-edges');
  // Each section says which image it reads: the edges, the prepared image (the linear chain).
  await openSection(page, 'edges');
  await expect(page.locator('[data-filter="edges"] [data-reads="prepared"]')).toBeVisible();
  await expert(page, 'Shapes');
  await expect(page.locator('[data-layer="cleaned"]')).toBeVisible({ timeout: 15_000 });
});

test('a photo can be analyzed smaller, its result keeps the full size', async ({ page }) => {
  test.setTimeout(120_000);
  await page.goto('/');
  // Dropped on the window (a file chooser opened from a detached input does not reach Firefox).
  const photo = readFileSync('../testdata/corpus/photos/colorful-underwater-landscape-of-a-coral-reef.jpg');
  await page.evaluate((b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], 'reef.jpg', { type: 'image/jpeg' }));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
  }, photo.toString('base64'));
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 60_000 });
  await expect(page.locator('footer')).toContainText('960×639');

  await expert(page, 'Preparation');
  await openSection(page, 'downscale');
  // 960 × 639 px: down to 1/3; 1/4 would be smaller than 256 × 256.
  await expect(size(page, '1/3')).toBeEnabled();
  await expect(size(page, '1/4')).toBeDisabled();
  await expect(page.locator('[data-size-choices]')).toContainText('faster');
  await size(page, '1/2').click();
  const status = page.locator('[data-filter="downscale"] [data-status]');
  await expect(status).toContainText('Reduced to 1/2', { timeout: 60_000 });
  await expect(page.locator('[data-layer="analyzed"]')).toBeVisible({ timeout: 15_000 });
  await shot(page, 'reef-half');
  // The size analyzed, in the technical details.
  await page.getByRole('switch', { name: 'Show technical details' }).click();
  await expect(page.locator('[data-filter="downscale"]')).toContainText('480×319');
  await page.getByRole('switch', { name: 'Show technical details' }).click();
  // The result keeps the image's size; back to automatic.
  await expect(page.locator('footer')).toContainText('960×639');
  await page.locator('[data-filter="downscale"]').getByRole('button', { name: 'Back to automatic' }).click();
  await expect(size(page, 'Automatic')).toBeChecked();
  await expect(status).toContainText('Full size', { timeout: 60_000 });
});
