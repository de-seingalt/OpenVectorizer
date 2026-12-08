import { expect, test } from '@playwright/test';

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

  // Corners tool: all round → no sharp corner; all sharp → every corner is sharp.
  const cornerCount = page.locator('#corners-label');
  await page.getByRole('radio', { name: 'All rounded' }).click();
  await expect(cornerCount).toContainText(/\b0 of [1-9]\d* sharp/);
  await page.getByRole('radio', { name: 'All sharp' }).click();
  await expect(cornerCount).toHaveText(/\b(\d+) of \1 sharp\s*$/);

  // Per-corner editing: double-click a marker rounds that corner (and its group).
  await page.getByRole('switch', { name: 'Show corners' }).click();
  const marker = page.locator('[data-corner]').first();
  // (A corner is drawn as an L: its bounding box center is off the stroke, so dispatch.)
  await marker.dispatchEvent('dblclick');
  await expect(cornerCount).not.toHaveText(/\b(\d+) of \1 sharp\s*$/);
  const resetCorners = page.getByRole('button', { name: /Undo corner edits/ });
  await expect(resetCorners).toBeVisible();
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
  await expect(cornerCount).toHaveText(/\b(\d+) of \1 sharp\s*$/);
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  const autoCorners = page.getByRole('radio', { name: 'Auto', exact: true });
  await autoCorners.click();
  await expect(autoCorners).toBeChecked();
  await page.screenshot({ path: 'test-results/screens/02c-corners.png' });

  // Guides: show them, turn one line off (the tracing ignores it), then undo the choice.
  await page.getByRole('switch', { name: /Show guides/ }).click();
  const guidesCount = page.locator('#guides-count');
  await expect(guidesCount).toContainText(/[1-9]\d* followed/);
  // (A horizontal line has an empty bounding box: dispatch the click instead of aiming at it.)
  await page.locator('[data-guide][data-status="followed"][aria-label^="Line"]').first().dispatchEvent('click');
  await expect(page.locator('[data-guide][data-status="off"]')).toHaveCount(1);
  await page.screenshot({ path: 'test-results/screens/02e-guides.png' });
  await page.getByRole('button', { name: /Undo guide choices/ }).click();
  await expect(page.locator('[data-guide][data-status="off"]')).toHaveCount(0);
  // Geometry 0: shapes are only candidates; a click forces one, which the tracing then follows.
  const geometry = page.getByRole('slider', { name: 'Geometry' });
  await geometry.focus();
  await geometry.press('Home');
  await expect(guidesCount).toContainText(/[1-9]\d* candidates?/);
  await page.locator('[data-guide][data-status="candidate"]').first().dispatchEvent('click');
  await expect(page.locator('[data-guide][data-status="forced"]')).toHaveCount(1);
  await page.screenshot({ path: 'test-results/screens/02f-forced-guide.png' });
  await page.getByRole('button', { name: /Undo guide choices/ }).click();
  await geometry.press('End');

  // Quality/time: the Fast mode vectorizes again, with its own hint; back to Balanced.
  const fast = page.getByRole('radio', { name: 'Fast' });
  await fast.click();
  await expect(fast).toBeChecked();
  await expect(page.getByText(/Analyzes up to 1 MP/)).toBeVisible();
  await expect(page.locator('footer')).toContainText('shapes');
  await page.getByRole('radio', { name: 'Balanced' }).click();
  await expect(page.getByText(/Analyzes up to 4 MP/)).toBeVisible();

  // Changing an option triggers a new vectorization.
  await page.getByRole('radio', { name: 'Photo' }).click();
  await expect(page.locator('footer')).toContainText('shapes');
  await page.getByRole('radio', { name: 'Vector' }).click();
  await page.screenshot({ path: 'test-results/screens/03-vector-only.png' });

  // Analysis tab (step 1): the summary of the raster analysis, and its maps drawn over the image.
  await page.getByRole('tab', { name: 'Analysis' }).click();
  await expect(page.getByRole('heading', { name: 'Noise model' })).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText(/Engine memory/)).toBeVisible();
  await page.getByRole('radio', { name: 'Edge points', exact: true }).click();
  const edgeLayer = page.locator('[data-layer="edges"]');
  await expect(edgeLayer).toBeVisible();
  await expect(page.locator('#layer-legend')).toContainText('Computed in');
  // The map has drawn pixels (edge points are opaque, the rest is clear).
  const drawn = () =>
    edgeLayer.locator('canvas').evaluate((c: HTMLCanvasElement) => {
      const d = c.getContext('2d')!.getImageData(0, 0, c.width, c.height).data;
      let n = 0;
      for (let i = 3; i < d.length; i += 4) if (d[i]! > 0) n++;
      return n;
    });
  await expect.poll(drawn).toBeGreaterThan(0);
  await page.screenshot({ path: 'test-results/screens/04-analysis.png' });
  await page.getByRole('radio', { name: 'Edge status', exact: true }).click();
  await expect(page.locator('[data-layer="status"]')).toBeVisible();
  await expect(page.locator('[data-legend="classes"]')).toContainText('Real edge');
  // Back to the settings: the result is shown again.
  await page.getByRole('tab', { name: 'Settings' }).click();
  await expect(page.getByRole('img', { name: 'Vector' })).toBeVisible();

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
