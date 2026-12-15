import { expect, test, type Page } from '@playwright/test';

/** Saves a screenshot for review when `SCREENSHOTS_DIR` is set (local runs only; CI skips it). */
async function shot(page: Page, name: string) {
  const dir = process.env.SCREENSHOTS_DIR;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
}

/** Switches to a mode (Simple, Retouch, Expert). */
async function mode(page: Page, name: 'Simple' | 'Retouch' | 'Expert') {
  await page.getByRole('tab', { name, exact: true }).first().click();
}

/** Opens a tab of the Expert mode. */
async function expert(page: Page, tab: string) {
  await mode(page, 'Expert');
  await page.locator('[data-expert-tabs]').getByRole('tab', { name: tab, exact: true }).click();
}

/** Opens a section of the panel shown (a second call leaves it open). */
async function openSection(page: Page, id: string) {
  const section = page.locator(`[data-filter="${id}"]`);
  if ((await section.getAttribute('data-selected')) !== 'true')
    await section.locator('[data-accordion-trigger]').click();
  await expect(section).toHaveAttribute('data-selected', 'true');
}

test('example image is vectorized and can be compared', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));

  await page.goto('/');
  await expect(page.getByText('Drop an image here')).toBeVisible();
  await page.screenshot({ path: 'test-results/screens/01-empty.png' });

  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });
  await expect(page.getByRole('img', { name: 'Vector' })).toBeVisible();
  await page.screenshot({ path: 'test-results/screens/02-result.png' });

  // Palette editor: one large bubble per output color, small bubbles = tints.
  const colors = page.getByRole('button', { name: /^Color #/ });
  await expect(colors).toHaveCount(4); // background, dark blue, yellow, orange: no blend color
  await page.screenshot({ path: 'test-results/screens/02a-palette.png' });

  // Drag the orange color onto the yellow one: they merge.
  const orange = colors.filter({ has: page.getByRole('button', { name: /^Shade #e6/ }) });
  const yellow = colors.filter({ has: page.getByRole('button', { name: /^Shade #e9/ }) });
  await orange.dragTo(yellow);
  await expect(colors).toHaveCount(3);

  // Keyboard split: pick the orange tint, then "New color".
  await page.getByRole('button', { name: /^Shade #e6/ }).press('Enter');
  await page.getByRole('button', { name: 'New color' }).click();
  await expect(colors).toHaveCount(4);
  await page.getByRole('button', { name: 'Undo palette changes' }).click();
  await expect(colors).toHaveCount(4);

  // Drag the orange tint itself onto the yellow color: it joins it, and the empty orange is gone.
  await page.getByRole('button', { name: /^Shade #e6/ }).dragTo(yellow);
  await expect(colors).toHaveCount(3);
  // The yellow keeps its color: it is averaged only on request.
  const joined = page.getByRole('button', { name: /^Color #e9c46a, 2 shades/ });
  await expect(joined).toHaveCount(1);
  await joined.click();
  await page.getByRole('button', { name: 'Use the average color' }).click();
  await expect(page.getByRole('button', { name: /^Color #e9c46a/ })).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo palette changes' }).click();
  await expect(colors).toHaveCount(4);

  // Limiting the number of colors regroups the tints.
  await page.getByRole('switch', { name: 'Automatic' }).click();
  const slider = page.getByRole('slider', { name: 'Maximum number of colors' });
  await slider.focus();
  for (let i = 0; i < 40; i++) await slider.press('ArrowLeft');
  await expect(colors).toHaveCount(2);
  await page.screenshot({ path: 'test-results/screens/02b-two-colors.png' });

  // The result is drawn inline as vectors (sharp at any zoom), not as an <img>.
  await expect(page.locator('svg[aria-label="Vector"] path').first()).toBeAttached();

  // Zoom: the buttons and the wheel change the zoom level (and nothing resets it).
  const zoomLevel = page.locator('[role=toolbar] span.tabular-nums');
  const level = async () => Number((await zoomLevel.textContent())?.replace(/\D/g, ''));
  const before = await level();
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await expect.poll(level).toBeGreaterThan(before);
  await page.mouse.move(400, 400);
  await page.mouse.wheel(0, 400);
  await expect.poll(level).toBeLessThan(before);
  await page.getByRole('button', { name: 'Fit to view' }).click();
  await expect.poll(level).toBe(before);

  // Corners (Expert › Finishing): all round → no sharp corner; all sharp → every corner is sharp.
  // The corners are drawn for display only there.
  await expert(page, 'Finishing');
  await expect(page.locator('[data-tab="finishing"] [data-selected="true"]')).toHaveCount(0);
  await openSection(page, 'corners');
  const cornerCount = page.locator('[data-filter="corners"] [data-status]');
  await page.getByRole('radio', { name: 'All rounded' }).click();
  await expect(cornerCount).toContainText(/\b0 of [1-9]\d* sharp/);
  await page.getByRole('radio', { name: 'All sharp' }).click();
  await expect(cornerCount).toHaveText(/\b(\d+) of \1 sharp\s*$/);
  await expect(page.locator('[data-corner]').first()).toHaveAttribute('aria-disabled', 'true');
  await page.locator('[data-corner]').first().dispatchEvent('dblclick');
  await expect(page.getByRole('button', { name: /Undo corner edits/ })).toHaveCount(0);

  // Per-corner editing, in Retouch only: double-click a marker rounds that corner (and its group).
  await mode(page, 'Retouch');
  await expect(page.locator('[data-more-tools]')).toBeVisible();
  await openSection(page, 'corners');
  const marker = page.locator('[data-corner]').first();
  await expect(marker).toHaveAttribute('aria-disabled', 'false');
  // (A corner is drawn as an L: its bounding box center is off the stroke, so dispatch.)
  await marker.dispatchEvent('dblclick');
  const resetCorners = page.getByRole('button', { name: /Undo corner edits/ });
  await expect(resetCorners).toBeVisible();
  await expect(page.locator('[data-filter="corners"] [data-status]')).toContainText(/changed/);
  // A click selects it: the panel shows it rounded, with its radius.
  await page.locator('[data-corner][aria-label^="Rounded"]').first().dispatchEvent('click');
  const panel = page.locator('[aria-labelledby="corner-title"]');
  await expect(panel.getByRole('radio', { name: 'Rounded' })).toBeChecked();
  await expect(panel.getByRole('slider', { name: 'Radius' })).toBeVisible();
  await page.screenshot({ path: 'test-results/screens/02d-corner-edit.png' });
  // Dragging the arc handle toward the apex makes the corner sharp.
  const handle = page.locator('[data-corner-handle]');
  const hb = await handle.boundingBox();
  if (!hb) throw new Error('no radius handle');
  // Direction from the handle to the apex (image px; the view scales both alike).
  const label = (await page.locator('[data-corner][aria-pressed="true"]').getAttribute('aria-label')) ?? '';
  const apex = label.match(/\((-?\d+), (-?\d+)\)/);
  if (!apex) throw new Error(`no apex in "${label}"`);
  const hx = Number(await handle.getAttribute('cx'));
  const hy = Number(await handle.getAttribute('cy'));
  const len = Math.hypot(Number(apex[1]) - hx, Number(apex[2]) - hy) || 1;
  const [ux, uy] = [(Number(apex[1]) - hx) / len, (Number(apex[2]) - hy) / len];
  await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
  await page.mouse.down();
  for (let k = 1; k <= 5; k++) {
    // Toward and past the apex.
    await page.mouse.move(hb.x + hb.width / 2 + 17 * k * ux, hb.y + hb.height / 2 + 17 * k * uy);
  }
  await page.mouse.up();
  await expect(panel.getByRole('radio', { name: 'Sharp' })).toBeChecked();
  await panel.getByRole('radio', { name: 'Sharp' }).click();
  await resetCorners.click();
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expert(page, 'Finishing');
  await openSection(page, 'corners');
  await expect(cornerCount).toHaveText(/\b(\d+) of \1 sharp\s*$/);
  const autoCorners = page.getByRole('radio', { name: 'Auto', exact: true });
  await autoCorners.click();
  await expect(autoCorners).toBeChecked();
  await page.screenshot({ path: 'test-results/screens/02c-corners.png' });

  // Guides, in Retouch: turn one line off (the tracing ignores it), then undo the choice.
  await mode(page, 'Retouch');
  await openSection(page, 'guides');
  await expect(page.locator('[data-filter="corners"]')).toHaveAttribute('data-selected', 'false');
  await expect(page.locator('[data-filter="guides"] [data-status]')).toContainText(/[1-9]\d* followed/);
  // (A horizontal line has an empty bounding box: dispatch the click instead of aiming at it.)
  await page.locator('[data-guide][data-status="followed"][aria-label^="Line"]').first().dispatchEvent('click');
  await expect(page.locator('[data-guide][data-status="off"]')).toHaveCount(1);
  await page.screenshot({ path: 'test-results/screens/02e-guides.png' });
  await page.getByRole('button', { name: /Undo guide choices/ }).click();
  await expect(page.locator('[data-guide][data-status="off"]')).toHaveCount(0);
  // Geometry 0 (Expert › Tracing): shapes are only candidates; a click forces one, which the
  // tracing then follows. The Tracing tab draws the guides for display only.
  await expert(page, 'Tracing');
  await openSection(page, 'geometry');
  const geometry = page.getByRole('slider', { name: 'Geometry' });
  await geometry.focus();
  await geometry.press('Home');
  await expect.poll(() => page.locator('[data-guide][data-status="candidate"]').count()).toBeGreaterThan(0);
  await expect(page.locator('[data-guide]').first()).toHaveAttribute('aria-disabled', 'true');
  await mode(page, 'Retouch');
  await openSection(page, 'guides');
  await page.locator('[data-guide][data-status="candidate"]').first().dispatchEvent('click');
  await expect(page.locator('[data-guide][data-status="forced"]')).toHaveCount(1);
  await page.screenshot({ path: 'test-results/screens/02f-forced-guide.png' });
  await page.getByRole('button', { name: /Undo guide choices/ }).click();
  await expert(page, 'Tracing');
  await openSection(page, 'geometry');
  await page.getByRole('slider', { name: 'Geometry' }).focus();
  await page.keyboard.press('End');
  await shot(page, 'modes-tracing');

  // Simple: four controls only (Detail, Colors, HQ, Pixel art); Geometry set by hand is kept as
  // the slider moves, and counted in the banner until "Reset all to automatic".
  await mode(page, 'Simple');
  const simple = page.locator('[data-simple]');
  await page.getByRole('switch', { name: 'Automatic' }).click();
  await expect(simple.getByRole('checkbox')).toHaveCount(2);
  await expect(simple.getByRole('switch')).toHaveCount(1);
  await expect(simple.getByRole('slider')).toHaveCount(1);
  await expect(simple.getByRole('slider', { name: 'Detail' })).toBeVisible();
  const banner = page.locator('[data-overrides]');
  await expect(banner).toContainText('1 manual setting is kept');
  await shot(page, 'round4-simple-banner');
  const detailSlider = simple.getByRole('slider', { name: 'Detail' });
  await detailSlider.focus();
  await detailSlider.press('Home');
  await expert(page, 'Tracing');
  await openSection(page, 'geometry');
  await expect(page.getByRole('slider', { name: 'Geometry' })).toHaveAttribute('aria-valuenow', '1');
  await expert(page, 'Palette');
  await openSection(page, 'smallest');
  await expect(page.getByRole('slider', { name: 'Smallest shape (px)' })).toHaveAttribute('aria-valuenow', '48');
  await mode(page, 'Simple');
  await page.getByRole('button', { name: 'Reset all to automatic' }).click();
  await expect(banner).toHaveCount(0);
  await page.getByRole('button', { name: 'Reset Detail to automatic' }).click();

  // HQ: a checkbox that vectorizes again.
  const hq = page.getByRole('checkbox', { name: 'High quality' });
  await expect(hq).not.toBeChecked();
  await hq.click();
  await expect(hq).toBeChecked();
  await expect(page.locator('footer')).toContainText('shapes');
  await hq.click();

  // Pixel art, forced on for an image that is not pixel art: HQ grays out, the choice is counted.
  const pixelArt = page.getByRole('checkbox', { name: 'Pixel art' });
  await expect(pixelArt).not.toBeChecked();
  await expect(page.locator('[data-pixel-state]')).toContainText('Not detected');
  await pixelArt.click();
  await expect(pixelArt).toBeChecked();
  await expect(page.locator('[data-pixel-state]')).toContainText('Forced on');
  await expect(hq).toBeDisabled({ timeout: 15_000 });
  await expect(banner).toContainText('1 manual setting');
  await shot(page, 'round4-pixel-forced');
  await page.getByRole('button', { name: 'Reset all to automatic' }).click();
  await expect(pixelArt).not.toBeChecked();
  await expect(hq).toBeEnabled({ timeout: 15_000 });

  // Changing an option triggers a new vectorization; a manual setting offers its reset to automatic.
  const detail = page.getByRole('slider', { name: 'Detail' });
  await detail.focus();
  await detail.press('ArrowRight');
  await expect(page.locator('footer')).toContainText('shapes');
  await page.getByRole('button', { name: 'Reset Detail to automatic' }).click();
  await expect(page.getByRole('button', { name: 'Reset Detail to automatic' })).toHaveCount(0);
  await page.getByRole('radio', { name: 'Vector' }).click();
  await page.screenshot({ path: 'test-results/screens/03-vector-only.png' });
  const vectorPaths = () => page.locator('svg[data-result]').innerHTML();
  // (Once the vectorization after the reset has answered.)
  await page.waitForTimeout(500);
  await expect(page.locator('[data-busy]')).toHaveCount(0, { timeout: 15_000 });
  const vectorBefore = await vectorPaths();

  // Three modes, Simple selected by default; Expert has its raster and vector tabs (docs/UI.md §9).
  await expect(page.locator('aside [role="tablist"]').first().getByRole('tab')).toHaveText([
    'Simple',
    'Retouch',
    'Expert',
  ]);
  await mode(page, 'Expert');
  await expect(page.locator('[data-group="raster"] [role="tab"]')).toHaveText([
    'Preparation',
    'Edges',
    'Shapes',
    'Zones',
    'Overview',
  ]);
  await expect(page.locator('[data-group="vector"] [role="tab"]')).toHaveText([
    'Palette',
    'Regions',
    'Tracing',
    'Finishing',
  ]);
  // The tab row is keyboard usable: the arrows move between the tabs of a group.
  await page.locator('[data-group="raster"] [role="tab"]').first().focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('[data-group="raster"] [role="tab"]').nth(1)).toBeFocused();

  // Preparation: the raster filters in their fixed order, each with its one view.
  await expert(page, 'Preparation');
  const preFilters = page.locator('[data-tab="preparation"] [data-filter]');
  await expect
    .poll(() => preFilters.evaluateAll((els) => els.map((e) => e.getAttribute('data-filter'))))
    .toEqual(['input', 'pixelArt', 'downscale', 'noise', 'cleanup']);
  // Every section closed at first; a click on a header opens it, a second click closes it again.
  await expect(page.locator('[data-tab="preparation"] [data-selected="true"]')).toHaveCount(0);
  const inputHeader = page.locator('[data-filter="input"] [data-accordion-trigger]');
  await inputHeader.click();
  await expect(page.locator('[data-filter="input"]')).toHaveAttribute('data-selected', 'true');
  await expect(page.locator('[data-layer="blocks"]')).toBeVisible({ timeout: 15_000 });
  // One view per section: no view switch.
  await expect(page.getByRole('group', { name: 'View' })).toHaveCount(0);
  await inputHeader.click();
  await expect(page.locator('[data-filter="input"]')).toHaveAttribute('data-selected', 'false');
  await inputHeader.click();
  // Technical figures are folded away; the global switch shows them, and is remembered.
  await expect(page.getByText(/Engine memory/)).toBeHidden();
  const technical = page.getByRole('switch', { name: 'Show technical details' });
  await technical.click();
  await expect(page.getByText(/Engine memory/)).toBeVisible({ timeout: 15_000 });
  // The image type is gone: no filter, no choice.
  await expect(page.locator('[data-filter="preset"]')).toHaveCount(0);
  await expect(page.getByText('Image type')).toHaveCount(0);
  await shot(page, 'modes-preparation');
  // The measurements of the vector tabs: the main colors are with the palette.
  await expert(page, 'Palette');
  await openSection(page, 'palette');
  await expect(page.locator('[data-filter="palette"]')).toContainText('Main colors');
  await page.getByRole('switch', { name: 'Show technical details' }).click();
  await expect(page.locator('[data-filter="palette"]').getByText('Main colors', { exact: true })).toBeHidden();

  // Overview: the relevant guides of every script over the processed image; no junction; each
  // script can be hidden.
  await expert(page, 'Overview');
  const guideLayer = page.locator('svg[data-guides]');
  await expect(guideLayer).toHaveAttribute('data-script', 'overview', { timeout: 15_000 });
  await expect.poll(async () => Number(await guideLayer.getAttribute('data-guides'))).toBeGreaterThan(0);
  await expect(page.locator('[data-guide][data-dropped="true"]')).toHaveCount(0);
  await expect(page.locator('[data-layer="cleaned"]')).toBeVisible();
  await expect(page.getByText(/junction/i)).toHaveCount(0);
  await page.locator('[data-guide]').last().dispatchEvent('click');
  await expect(page.locator('[data-selected-guide]')).toContainText('relevance');
  await shot(page, 'modes-overview');
  const overviewCount = Number(await guideLayer.getAttribute('data-guides'));
  await page.getByRole('button', { name: 'Show Edges' }).click();
  await expect.poll(async () => Number(await guideLayer.getAttribute('data-guides'))).toBeLessThan(overviewCount);
  await page.getByRole('button', { name: 'Show Edges' }).click();
  await expect.poll(async () => Number(await guideLayer.getAttribute('data-guides'))).toBe(overviewCount);

  // Every raster analysis has its place in the overview: the guide scripts, and the maps of the
  // Edges, Shapes and Zones tabs under the guides, one at a time.
  await expect(page.locator('[data-overview-script]')).toHaveCount(3);
  const maps = page.locator('[data-overview-map]');
  await expect
    .poll(() => maps.evaluateAll((els) => els.map((e) => e.getAttribute('data-overview-map'))))
    .toEqual(['zones', 'salient', 'smooth', 'busy', 'thresholds']);
  await page.locator('[data-overview-map="zones"] button').click();
  await expect(page.locator('[data-layer="zones"]')).toBeVisible({ timeout: 15_000 });
  await expect(guideLayer).toHaveAttribute('data-script', 'overview');
  await expect.poll(async () => Number(await guideLayer.getAttribute('data-guides'))).toBe(overviewCount);
  await page.locator('[data-overview-map="salient"] button').click();
  await expect(page.locator('[data-layer="salient"]')).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('[data-overview-map="zones"] button')).toHaveAttribute('aria-pressed', 'false');
  await page.locator('[data-overview-map="salient"] button').click();
  await expect(page.locator('[data-layer="cleaned"]')).toBeVisible({ timeout: 15_000 });

  // Zones: the salient zones and the smooth areas, display only, each with its one view.
  await expert(page, 'Zones');
  await openSection(page, 'salient');
  await expect(page.locator('[data-layer="salient"]')).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('[data-legend="salient"]')).toBeVisible();
  await openSection(page, 'smooth');
  await expect(page.locator('[data-layer="smooth"]')).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('[data-filter="smooth"] [data-status]')).toContainText(/gradient/);
  await expect(page.locator('[data-legend="smooth"]')).toBeVisible();

  // Edges: the section shows its input and all of its guides, the dropped ones dashed.
  await expert(page, 'Edges');
  await expect(page.locator('svg[data-guides]')).toHaveCount(0);
  await openSection(page, 'edges');
  await expect(guideLayer).toHaveAttribute('data-script', 'edges');
  await expect(page.locator('[data-layer="input"]')).toBeVisible();
  // Opening it leaves the minimum relevance on automatic.
  await expect(page.getByRole('button', { name: 'Reset Minimum relevance to automatic' })).toHaveCount(0);
  // A higher minimum relevance drops more guides (display only).
  const dropped = () => page.locator('[data-guide][data-dropped="true"]').count();
  const droppedBefore = await dropped();
  await page.locator('[data-relevance="edges"] [role="slider"]').focus();
  await page.keyboard.press('End');
  await expect.poll(dropped).toBeGreaterThan(droppedBefore);
  await shot(page, 'modes-edges');
  await page.getByRole('button', { name: 'Reset Minimum relevance to automatic' }).click();
  // Edge sharpness, in the Edges section: the kept edges colored by their measured blur, the
  // others gray, with a legend in plain words; no separate section.
  await expect(page.locator('[data-filter="sharpness"]')).toHaveCount(0);
  const legend = page.locator('[data-filter="edges"] [data-legend="sharpness"]');
  await expect(legend).toContainText('Edge sharpness');
  await expect(legend).toContainText('Sharp edge');
  await expect(legend).toContainText('Blurred edge');
  await expect(legend).toContainText('Not kept');
  await expect.poll(() => page.locator('[data-sharpness="measured"]').count()).toBeGreaterThan(0);
  await expect(page.locator('[data-guide][data-dropped="true"] [data-sharpness]')).toHaveCount(0);
  // A second click on the header closes it: the original alone.
  await page.locator('[data-filter="edges"] [data-accordion-trigger]').click();
  await expect(page.locator('svg[data-guides]')).toHaveCount(0);

  // Tracing › Boundaries: the boundary status (from the posterization) is a vector analysis.
  await expert(page, 'Tracing');
  await openSection(page, 'boundaries');
  await expect(page.locator('[data-layer="status"]')).toBeVisible();
  await expect(page.locator('[data-legend="classes"]')).toContainText('Real edge');

  await expert(page, 'Preparation');
  // The example is a sharp drawing: its clean-up is off on automatic, and turning it off by hand
  // changes nothing (research 14 §8).
  await expect(page.locator('[data-filter="cleanup"]')).toContainText('Automatic: off, sharp image');
  await page.getByRole('switch', { name: 'Use Clean-up' }).click();
  await expect(page.locator('[data-filter="cleanup"]')).toContainText('Off');
  await mode(page, 'Simple');
  await expect(page.getByRole('img', { name: 'Vector' })).toBeVisible();
  await expect.poll(vectorPaths, { timeout: 15_000 }).toBe(vectorBefore);
  await expert(page, 'Preparation');
  await page.getByRole('switch', { name: 'Use Clean-up' }).click();
  await expect(page.locator('[data-filter="cleanup"]')).toContainText('Automatic: off, sharp image');
  await mode(page, 'Simple');
  await expect.poll(vectorPaths, { timeout: 15_000 }).toBe(vectorBefore);

  // Language: switching to French translates the UI and <html lang>; the choice survives a reload.
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await page.getByRole('button', { name: /^Language/ }).click();
  await page.getByRole('menuitemradio', { name: 'Français' }).click();
  await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
  await expect(page.getByRole('button', { name: 'Ouvrir' })).toBeVisible();
  await expect(page.locator('footer')).toContainText('formes');
  await page.reload();
  await expect(page.getByText('Déposez une image ici')).toBeVisible();
  await page.getByRole('button', { name: /^Langue/ }).click();
  await page.getByRole('menuitemradio', { name: 'English' }).click();
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await expect(page.getByText('Drop an image here')).toBeVisible();

  expect(errors).toEqual([]);
});

/**
 * Drops a generated fake pixel-art image: a 16 × 12 sprite enlarged by a non-integer factor,
 * slightly blurred (bleeding borders), saved as JPEG.
 */
async function dropPixelArt(page: Page) {
  await page.evaluate(async () => {
    const [cols, rows, cell] = [16, 12, 13.5];
    const colors = ['#1d4ed8', '#f59e0b', '#16a34a', '#dc2626', '#f8fafc'];
    const small = document.createElement('canvas');
    small.width = cols;
    small.height = rows;
    const s = small.getContext('2d')!;
    for (let y = 0; y < rows; y++)
      for (let x = 0; x < cols; x++) {
        s.fillStyle = colors[(x * 7 + y * 3 + ((x * y) % 5)) % colors.length]!;
        s.fillRect(x, y, 1, 1);
      }
    const sharp = document.createElement('canvas');
    sharp.width = Math.round(cols * cell);
    sharp.height = Math.round(rows * cell);
    const n = sharp.getContext('2d')!;
    n.imageSmoothingEnabled = false;
    n.drawImage(small, 0, 0, sharp.width, sharp.height);
    // Bleeding borders: a slight blur of the enlarged image.
    const big = document.createElement('canvas');
    big.width = sharp.width;
    big.height = sharp.height;
    const g = big.getContext('2d')!;
    g.filter = 'blur(0.8px)';
    g.drawImage(sharp, 0, 0);
    const blob = await new Promise<Blob>((resolve) => big.toBlob((b) => resolve(b!), 'image/jpeg', 0.85));
    const data = new DataTransfer();
    data.items.add(new File([blob], 'sprite.jpg', { type: 'image/jpeg' }));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
  });
}

test('pixel art: a square drawn around one pixel snaps the grid, drawn on the preview', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto('/');
  await dropPixelArt(page);
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 30_000 });
  await expert(page, 'Preparation');
  await page.locator('[data-filter="pixelArt"] [data-accordion-trigger]').click();
  await expect(page.locator('[data-filter="pixelArt"]')).toContainText(/\d+ × \d+ pixels/, { timeout: 15_000 });
  // Before / after: the normalized pixel art over the original.
  await expect(page.locator('[data-layer="pixelArt"]')).toBeVisible();
  await expect(page.locator('svg[data-grid]')).toBeVisible();

  // A sloppy square (about 15 % too large, off by a few pixels) around the cell (5, 4).
  await page.getByRole('button', { name: 'Draw a square around one pixel' }).click();
  const img = await page.locator('img[alt="Original"]').boundingBox();
  const scale = img!.width / Math.round(16 * 13.5);
  const [x0, y0, side] = [5 * 13.5 + 3, 4 * 13.5 - 2, 13.5 * 1.15];
  await page.mouse.move(img!.x + x0 * scale, img!.y + y0 * scale);
  await page.mouse.down();
  await page.mouse.move(img!.x + (x0 + side) * scale, img!.y + (y0 + side) * scale, { steps: 5 });
  await page.mouse.up();
  await expect(page.locator('[data-snap]')).toContainText('Grid snapped', { timeout: 15_000 });
  const snapped = await page.locator('[data-snap]').innerText();
  const cell = Number(/([\d.]+) px cells/.exec(snapped)![1]);
  expect(Math.abs(cell - 13.5)).toBeLessThan(0.3);
  await expect(page.locator('[data-filter="pixelArt"]')).toContainText('set by hand', { timeout: 15_000 });
  const lines = (await page.locator('svg[data-grid]').getAttribute('data-grid'))!.split('x').map(Number);
  expect(lines[0]).toBeGreaterThanOrEqual(16);
  expect(lines[1]).toBeGreaterThanOrEqual(12);
  await shot(page, 'round3-pixel-grid');

  // Rounding: the single refinement of pixel art.
  await page.getByRole('slider', { name: 'Rounding' }).focus();
  await page.keyboard.press('End');
  await expect(page.locator('[data-filter="pixelArt"]')).toContainText('100');
  // The skipped stages say so.
  await expert(page, 'Edges');
  await expect(page.locator('[data-filter="edges"]')).toHaveAttribute('data-skipped', 'true');
  await expect(page.locator('[data-filter="edges"]')).toContainText('Not used for pixel art');
  await expert(page, 'Shapes');
  await expect(page.locator('[data-filter="grid"]')).toBeVisible();
  await shot(page, 'modes-pixel-shapes');
  // The overview: the grid alone among the scripts; no map of the stages pixel art skips.
  await expert(page, 'Overview');
  await expect(page.locator('[data-overview-script]')).toHaveCount(1);
  await expect(page.locator('[data-overview-script="grid"]')).toBeVisible();
  await expect
    .poll(() =>
      page.locator('[data-overview-map]').evaluateAll((els) => els.map((e) => e.getAttribute('data-overview-map'))),
    )
    .toEqual(['zones', 'salient', 'smooth']);
  await expert(page, 'Finishing');
  await expect(page.locator('[data-pixel-note]')).toBeVisible();

  // Detected automatically: the Simple checkbox shows it; unchecking forces it off, and back.
  await expert(page, 'Preparation');
  await page.getByRole('button', { name: 'Reset the grid to automatic' }).click();
  await mode(page, 'Simple');
  const pixelArt = page.getByRole('checkbox', { name: 'Pixel art' });
  await expect(pixelArt).toBeChecked({ timeout: 15_000 });
  await expect(page.locator('[data-pixel-state]')).toContainText('Detected automatically');
  await expect(page.getByRole('checkbox', { name: 'High quality' })).toBeDisabled();
  await shot(page, 'round4-pixel-detected');
  await pixelArt.click();
  await expect(pixelArt).not.toBeChecked();
  await expect(page.locator('[data-pixel-state]')).toContainText('Forced off');
  await expect(page.getByRole('checkbox', { name: 'High quality' })).toBeEnabled({ timeout: 15_000 });
  await page.getByRole('button', { name: 'Reset all to automatic' }).click();
  await expect(pixelArt).toBeChecked({ timeout: 15_000 });
  expect(errors).toEqual([]);
});

test('the technical-details switch is shared by the Expert tabs and survives a reload', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });
  await expert(page, 'Preparation');
  const technical = page.getByRole('switch', { name: 'Show technical details' });
  await expect(technical).not.toBeChecked();
  await technical.click();
  await expert(page, 'Finishing');
  await expect(technical).toBeChecked();
  await page.reload();
  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });
  await expert(page, 'Overview');
  await expect(technical).toBeChecked();
  // Every fold opens with it: the overview's figures are shown.
  await expect(page.locator('[data-filter="overview"] [data-tech]')).toContainText('Edges', { timeout: 15_000 });
  await technical.click();
  await expect(technical).not.toBeChecked();
});
