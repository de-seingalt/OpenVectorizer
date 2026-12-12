import { expect, test, type Page } from '@playwright/test';

/** Drops a generated photo-sized image (above the 1 MP budget of HQ off) on the window. */
async function dropLargeImage(page: Page, width: number, height: number) {
  await page.evaluate(
    async ([w, h]) => {
      const canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const g = canvas.getContext('2d')!;
      const sky = g.createLinearGradient(0, 0, w, h);
      sky.addColorStop(0, '#1e3a8a');
      sky.addColorStop(1, '#f59e0b');
      g.fillStyle = sky;
      g.fillRect(0, 0, w, h);
      for (let i = 0; i < 60; i++) {
        g.fillStyle = `hsl(${(i * 47) % 360} 70% 50%)`;
        g.beginPath();
        g.arc((i * 137) % w, (i * 89) % h, 20 + (i % 7) * 15, 0, 2 * Math.PI);
        g.fill();
      }
      const blob = await new Promise<Blob>((resolve) => canvas.toBlob((b) => resolve(b!), 'image/png'));
      const data = new DataTransfer();
      data.items.add(new File([blob], 'large.png', { type: 'image/png' }));
      window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
    },
    [width, height],
  );
}

/**
 * Screen boxes of the original and of the drawn vector paths, as [left, top, right, bottom]: each
 * path's box in its own coordinates, mapped to the screen through the view boxes it is drawn in.
 */
function boxes(page: Page) {
  return page.evaluate(() => {
    const img = document.querySelector('img[alt="Original"]')!.getBoundingClientRect();
    const result = document.querySelector('svg[data-result]')!;
    let l = Infinity;
    let t = Infinity;
    let r = -Infinity;
    let b = -Infinity;
    for (const p of result.querySelectorAll('path')) {
      const box = p.getBBox();
      const m = p.getScreenCTM()!;
      for (const [x, y] of [
        [box.x, box.y],
        [box.x + box.width, box.y + box.height],
      ] as const) {
        const sx = m.a * x + m.c * y + m.e;
        const sy = m.b * x + m.d * y + m.f;
        l = Math.min(l, sx);
        t = Math.min(t, sy);
        r = Math.max(r, sx);
        b = Math.max(b, sy);
      }
    }
    return { image: [img.left, img.top, img.right, img.bottom], vector: [l, t, r, b] };
  });
}

async function expectAligned(page: Page) {
  const { image, vector } = await boxes(page);
  for (let i = 0; i < 4; i++) expect(Math.abs(vector[i]! - image[i]!), `edge ${i}`).toBeLessThan(1.5);
}

test('a result traced above the pixel cap stays aligned, and the busy state shows meanwhile', async ({ page }) => {
  test.setTimeout(120_000);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto('/');
  await dropLargeImage(page, 1800, 1100);
  const footer = page.locator('footer');
  await expect(footer).toContainText('shapes', { timeout: 60_000 });
  await expectAligned(page);

  // Change a setting (HQ: every stage on this large image), then zoom while it computes.
  const busy = page.locator('[data-busy]');
  const vector = page.locator('svg[aria-label^="Vector"]');
  await page.getByRole('checkbox', { name: 'High quality' }).click();
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('button', { name: 'Zoom in' }).click();

  // Busy: the indicator, the faded previous result with its label, the status bar.
  await expect(busy).toBeVisible();
  await expect(busy).toContainText('Updating…');
  await expect(page.locator('[data-stale-label]')).toHaveText(/previous result/);
  await expect(vector).toHaveAttribute('data-stale', 'true');
  await expect(page.getByRole('application', { name: 'Preview' })).toHaveAttribute('aria-busy', 'true');
  await expect(footer.getByRole('status')).toContainText('Updating…');
  await page.screenshot({ path: 'test-results/screens/05-updating.png' });

  // The new result: busy state gone, drawn over the image at the current zoom.
  await expect(footer.getByRole('status')).toContainText('shapes', { timeout: 60_000 });
  await expect(busy).toBeHidden();
  await expect(vector).toHaveAttribute('data-stale', 'false');
  await expect(page.getByRole('application', { name: 'Preview' })).toHaveAttribute('aria-busy', 'false');
  await expectAligned(page);
  await page.getByRole('button', { name: 'Fit to view' }).click();
  await expectAligned(page);
  await page.mouse.move(500, 400);
  await page.mouse.wheel(0, -300);
  await expectAligned(page);

  expect(errors).toEqual([]);
});

/** Saves a screenshot for review when `SCREENSHOTS_DIR` is set (local runs only; CI skips it). */
async function shot(page: Page, name: string) {
  const dir = process.env.SCREENSHOTS_DIR;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
}

test('the Inspect lens shows the other image around the pointer, at a constant size', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto('/');
  await page.getByRole('button', { name: 'Try an example' }).click();
  await expect(page.locator('footer')).toContainText('shapes', { timeout: 15_000 });

  // Compare mode: no Inspect button, and the key does nothing.
  const button = page.getByRole('button', { name: 'Inspect (I)' });
  await expect(button).toHaveCount(0);
  const lens = page.locator('[data-lens]');
  const preview = page.getByRole('application', { name: 'Preview' });
  const center = async () => {
    const b = (await preview.boundingBox())!;
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2 - 20);
  };

  // Result mode: the key toggles the lens; it shows the original on hover.
  await page.getByRole('radio', { name: 'Vector' }).click();
  await expect(button).toBeVisible();
  await page.keyboard.press('i');
  await expect(button).toHaveAttribute('aria-pressed', 'true');
  await center();
  await expect(lens).toHaveAttribute('data-lens', 'original');
  await expect(page.locator('[data-lens-image]')).toBeAttached();
  const size = async () => (await lens.boundingBox())!.width;
  const before = await size();
  expect(Math.abs(before - 180)).toBeLessThan(2);
  await shot(page, 'inspect-result-fit');

  // Same size on screen at another zoom level.
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await center();
  await expect.poll(size).toBeCloseTo(before, 0);
  await shot(page, 'inspect-result-zoom');

  // `]` enlarges it (remembered), `[` brings it back; the pointer leaving the preview hides it.
  await page.keyboard.press(']');
  await expect.poll(size).toBeCloseTo(before + 20, 0);
  await page.keyboard.press('[');
  await expect.poll(size).toBeCloseTo(before, 0);
  await page.mouse.move(1200, 400); // over the side panel
  await expect(lens).toHaveCount(0);

  // Original mode: the lens shows the result (drawn as vectors).
  await page.getByRole('radio', { name: 'Original' }).click();
  await center();
  await expect(lens).toHaveAttribute('data-lens', 'result');
  await expect(page.locator('svg[data-result]')).toBeAttached();
  await shot(page, 'inspect-original-zoom');
  await page.getByRole('button', { name: 'Fit to view' }).click();
  await center();
  await expect.poll(size).toBeCloseTo(before, 0);
  await shot(page, 'inspect-original-fit');

  // Esc turns it off; the button turns it back on.
  await page.keyboard.press('Escape');
  await expect(lens).toHaveCount(0);
  await expect(page.locator('svg[data-result]')).toHaveCount(0);
  await button.click();
  await center();
  await expect(lens).toBeVisible();
  await button.click();
  await expect(lens).toHaveCount(0);
  expect(errors).toEqual([]);
});
