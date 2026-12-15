import { expect, test } from '@playwright/test';
import { apiLogin, ensureOwner, wav } from './helpers';

test.describe.configure({ mode: 'serial' });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

test('upload survives a dropped connection and lands in the library', async ({
  page,
  baseURL
}, testInfo) => {
  await apiLogin(page, baseURL!);
  let cut = 0;
  // The first PATCH dies mid-way, like Wi-Fi dropping on a phone.
  await page.route('**/api/uploads/*', async (route) => {
    if (route.request().method() === 'PATCH' && cut++ === 0) return route.abort('connectionreset');
    return route.continue();
  });
  await page.goto('/');
  const name = `retomado-${testInfo.project.name}.wav`;
  await page.locator('input[type=file]').setInputFiles({
    name,
    mimeType: 'audio/wav',
    buffer: wav(300_000)
  });
  const tray = page.getByRole('region', { name: 'Envios' });
  await expect(tray).toBeVisible();
  await expect(tray.getByText('Tudo guardado na sua biblioteca')).toBeVisible({ timeout: 20_000 });
  expect(cut).toBeGreaterThan(1);
  await page.screenshot({ path: testInfo.outputPath('tray.png') });
  const items = await (await page.request.get('/api/media')).json();
  expect(items.some((m: { name: string }) => m.name === name)).toBeTruthy();
});

test('format the server refuses shows a clear error and is not retried forever', async ({
  page,
  baseURL
}, testInfo) => {
  await apiLogin(page, baseURL!);
  await page.goto('/');
  await page.locator('input[type=file]').setInputFiles({
    name: `programa-${testInfo.project.name}.mp4`,
    mimeType: 'video/mp4',
    buffer: Buffer.from('MZ' + 'x'.repeat(200))
  });
  const tray = page.getByRole('region', { name: 'Envios' });
  await expect(tray.getByText(/Formato não permitido/)).toBeVisible({ timeout: 10_000 });
  await expect(tray.getByText(/1 envio com problema/)).toBeVisible();
});
