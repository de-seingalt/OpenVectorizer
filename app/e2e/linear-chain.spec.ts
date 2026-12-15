import { expect, test, type Page } from '@playwright/test';

// The linear chain (docs/research/14-linear-chain.md §2): the tabs and their sections follow the
// order in which the stages run, and a setting sits with the first stage it acts on.

/** Saves a screenshot for review when `SCREENSHOTS_DIR` is set. */
async function shot(page: Page, name: string) {
  const dir = process.env.SCREENSHOTS_DIR;
  if (!dir) return;
  await page.waitForTimeout(800);
  await expect(page.locator('[data-busy]')).toHaveCount(0, { timeout: 60_000 });
  await page.screenshot({ path: `${dir}/linear-chain-${name}.png` });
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

const sectionIds = (page: Page) =>
  page.locator('[data-filter]').evaluateAll((els) => els.map((e) => e.getAttribute('data-filter')));

test('the tabs and sections follow the chain', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });

  await expert(page, 'Preparation');
  await expect.poll(() => sectionIds(page)).toEqual(['input', 'pixelArt', 'downscale', 'noise', 'cleanup']);
  await shot(page, 'preparation');
  await expect(page.locator('[data-group="vector"] [role="tab"]')).toHaveText([
    'Palette',
    'Regions',
    'Tracing',
    'Finishing',
  ]);

  // The smallest shape is applied by the palette; the cut-outs and seams are the output, last.
  await expert(page, 'Palette');
  await expect.poll(() => sectionIds(page)).toEqual(['palette', 'smallest']);
  await openSection(page, 'smallest');
  await expect(page.getByRole('slider', { name: 'Smallest shape (px)' })).toBeVisible();
  await shot(page, 'palette-smallest');

  // Regions before Tracing: the repair, then the small regions merged by Scale.
  await expert(page, 'Regions');
  await expect.poll(() => sectionIds(page)).toEqual(['repair', 'small']);
  await openSection(page, 'small');
  await expect(page.getByRole('slider', { name: 'Scale' })).toBeVisible();
  await shot(page, 'regions-small');

  await expert(page, 'Tracing');
  await expect.poll(() => sectionIds(page)).toEqual(['boundaries', 'geometry']);
  await openSection(page, 'geometry');
  await expect(page.getByRole('slider', { name: 'Scale' })).toHaveCount(0);

  await expert(page, 'Finishing');
  await expect.poll(() => sectionIds(page)).toEqual(['corners', 'regularity', 'seams']);
  await openSection(page, 'seams');
  await expect(page.getByRole('switch', { name: 'Cut-out shapes' })).toBeVisible();
  await shot(page, 'finishing-seams');
});
