import { expect, test } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { apiLogin, ensureOwner } from './helpers';

test.describe.configure({ mode: 'serial' });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

test('save on this device, play the local copy, and open it without a connection', async ({
  page,
  context,
  baseURL
}, testInfo) => {
  await apiLogin(page, baseURL!);
  const name = `offline-${testInfo.project.name}.webm`;
  const up = await page.request.post('/api/media', {
    headers: { origin: baseURL! },
    multipart: {
      file: {
        name,
        mimeType: 'video/webm',
        buffer: readFileSync(join(process.cwd(), 'tests/e2e/fixtures/clip.webm'))
      }
    }
  });
  expect(up.ok()).toBeTruthy();

  await page.goto('/');
  await page.evaluate(() => navigator.serviceWorker.ready);
  // From the player, keep it on the device (any profile can).
  await page.getByRole('button', { name: 'Abrir ' + name }).first().click();
  await page.getByRole('button', { name: /Guardar neste aparelho/ }).click();
  await expect(page.getByText(`${name} disponível sem internet`)).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('.viewer').getByRole('button', { name: /Neste aparelho/ })).toBeDisabled();
  await page.getByRole('button', { name: 'Fechar player' }).click();

  // The device page lists it as ready.
  await page.goto('/');
  await page.locator('.sidebar nav').getByRole('button', { name: 'Neste aparelho' }).click();
  await expect(page.getByRole('heading', { name: 'Neste aparelho', exact: true })).toBeVisible();
  await expect(page.locator('.offline-list li', { hasText: name })).toContainText('Pronto');
  await page.screenshot({ path: testInfo.outputPath('device.png'), fullPage: true });

  // Playing uses the local copy (blob:) instead of the stream.
  await page.locator('.offline-list li', { hasText: name }).getByRole('button', { name: 'Abrir' }).click();
  await expect(page.locator('.viewer video')).toHaveAttribute('src', /^blob:/);
  await page.getByRole('button', { name: 'Fechar player' }).click();

  // Away from home: the server is unreachable, the app still opens and plays.
  await context.setOffline(true);
  await page.reload();
  await expect(page.getByText('SEM CONEXÃO COM A CASA')).toBeVisible();
  const row = page.locator('.offline-list li', { hasText: name });
  await row.getByRole('button', { name: 'Abrir' }).click();
  const video = page.locator('.offline-player video');
  await expect(video).toHaveAttribute('src', /^blob:/);
  await expect
    .poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState), { timeout: 10_000 })
    .toBeGreaterThan(0);
  await page.screenshot({ path: testInfo.outputPath('offline.png'), fullPage: true });
  await video.evaluate((v: HTMLVideoElement) => {
    v.currentTime = 6;
    v.dispatchEvent(new Event('pause'));
  });

  // Back home: the position watched offline is sent.
  await context.setOffline(false);
  await page.reload();
  await expect
    .poll(
      async () => {
        const list = await (await page.request.get('/api/media')).json();
        return list.find((m: { name: string }) => m.name === name)?.seconds;
      },
      { timeout: 10_000 }
    )
    .toBeGreaterThan(5);
});
