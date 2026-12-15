import { expect, test, type Page } from '@playwright/test';

// Screenshots for review (docs/UI.md §9): the three modes and every Expert tab with a section
// open, on the example image, a photo and the coral reef of the benchmark corpus. Runs only when
// SCREENSHOTS_DIR is set, on Chromium:
//   SCREENSHOTS_DIR=DIR pnpm test:e2e screens --project chromium
const dir = process.env.SCREENSHOTS_DIR;
const prefix = process.env.SCREENSHOTS_PREFIX ?? 'ui';
const IMAGES = [
  ['photo', '../testdata/corpus/photos/old-door-chania.jpg'],
  ['reef', '../testdata/corpus/photos/colorful-underwater-landscape-of-a-coral-reef.jpg'],
] as const;

/** The section opened in each Expert tab for its second screenshot. */
const SECTIONS: Record<string, string[]> = {
  Preparation: ['noise', 'cleanup'],
  Edges: ['thresholds', 'edges', 'busy'],
  Shapes: ['shapes', 'strokes'],
  Zones: ['zones', 'salient', 'smooth'],
  Overview: [],
  Palette: ['palette', 'smallest'],
  Regions: ['repair', 'small'],
  Tracing: ['boundaries', 'geometry'],
  Finishing: ['corners', 'seams'],
};

test.use({ viewport: { width: 1280, height: 1000 } });

async function shot(page: Page, name: string) {
  // (Let the maps and the summary of the step settle: the busy state shows after a delay.)
  await page.waitForTimeout(800);
  for (const tab of await page.locator('[data-tab]').all())
    await expect(tab).toHaveAttribute('aria-busy', 'false', { timeout: 60_000 });
  await expect(page.locator('[data-busy]')).toHaveCount(0, { timeout: 60_000 });
  await page.waitForTimeout(600);
  await page.screenshot({ path: `${dir}/${prefix}-${name}.png` });
}

async function openSection(page: Page, id: string) {
  const header = page.locator(`[data-filter="${id}"] button[aria-expanded]`).first();
  if ((await header.getAttribute('aria-expanded')) !== 'true') await header.click();
}

async function tour(page: Page, name: string) {
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 120_000 });
  await page.getByRole('tab', { name: 'Simple' }).click();
  await shot(page, `${name}-simple`);
  await page.getByRole('tab', { name: 'Retouch' }).click();
  await openSection(page, 'colors');
  await shot(page, `${name}-retouch-colors`);
  await openSection(page, 'corners');
  await shot(page, `${name}-retouch-corners`);
  await page.getByRole('tab', { name: 'Expert' }).click();
  for (const [tab, sections] of Object.entries(SECTIONS)) {
    const slug = tab.toLowerCase();
    await page.locator('[data-expert-tabs]').getByRole('tab', { name: tab, exact: true }).click();
    await shot(page, `${name}-expert-${slug}`);
    for (const id of sections) {
      await openSection(page, id);
      await shot(page, `${name}-expert-${slug}-${id}`);
    }
    if (tab === 'Overview') {
      // Each map under the guides, one at a time.
      for (const m of ['zones', 'salient', 'smooth', 'busy']) {
        await page.locator(`[data-overview-map="${m}"] button`).click();
        await shot(page, `${name}-expert-overview-${m}`);
      }
      await page.locator('[data-overview-map="busy"] button').click();
    }
  }
}

async function open(page: Page, file: string) {
  await page.getByRole('tab', { name: 'Simple' }).click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('button', { name: /^Open/ }).first().click();
  await (await chooser).setFiles(file);
}

test('three modes screenshots', async ({ page, browserName }) => {
  test.skip(!dir || browserName !== 'chromium', 'screenshots for review only');
  test.setTimeout(900_000);
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await tour(page, 'example');
  for (const [name, file] of IMAGES) {
    await open(page, file);
    await tour(page, name);
  }

  // One section with every Technical details fold open (the global switch).
  await page.locator('[data-expert-tabs]').getByRole('tab', { name: 'Edges', exact: true }).click();
  await openSection(page, 'edges');
  const technical = page.getByRole('switch', { name: 'Show technical details' });
  await technical.click();
  await shot(page, 'reef-expert-edges-technical');
  await technical.click();
  // And the perception maps' figures.
  await page.locator('[data-expert-tabs]').getByRole('tab', { name: 'Zones', exact: true }).click();
  await openSection(page, 'smooth');
  await technical.click();
  await shot(page, 'reef-expert-zones-smooth-technical');
  await technical.click();
});
