import { expect, test } from '@playwright/test';
import { join } from 'node:path';
import { apiLogin, ensureOwner } from './helpers';

test.describe.configure({ mode: 'serial' });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

test('admin adds a .torrent, pauses, resumes and cancels it', async ({ page, baseURL }, testInfo) => {
  await apiLogin(page, baseURL!);
  await page.goto('/');
  await page.locator('.sidebar nav').getByRole('button', { name: 'Torrents' }).click();
  await expect(page.getByRole('heading', { name: 'Torrents', exact: true })).toBeVisible();
  await expect(page.getByText('não busca nem indexa torrents')).toBeVisible();

  // Something that is not a magnet never reaches the server.
  await page.getByLabel('Link magnet').fill('http://exemplo.com/a.torrent');
  await expect(page.getByRole('button', { name: 'Baixar' })).toBeDisabled();
  await page.getByLabel('Link magnet').fill('magnet:?dn=sem-hash');
  await page.getByRole('button', { name: 'Baixar' }).click();
  await expect(page.getByRole('alert')).toContainText('link magnet');

  // A .torrent nobody seeds: its size is read, then it waits for peers.
  await page
    .locator('input[type=file][accept*=torrent]')
    .setInputFiles(join(process.cwd(), 'tests/e2e/fixtures/sem-seed.torrent'));
  const row = page.locator('.torrent-list li', { hasText: 'Documentario de Teste.webm' });
  await expect(row).toContainText('de 64 KB', { timeout: 15_000 });
  await page.screenshot({ path: testInfo.outputPath('torrents.png'), fullPage: true });
  await row.getByRole('button', { name: /^Pausar/ }).click();
  await expect(row).toContainText('Pausado');
  await row.getByRole('button', { name: /^Continuar/ }).click();
  await expect(row).not.toContainText('Pausado');
  await row.getByRole('button', { name: /^Cancelar e apagar/ }).click();
  await expect(row).toHaveCount(0);
});

test('a profile without permission does not see torrents', async ({ browser, baseURL }, testInfo) => {
  const ctx = await browser.newContext({ baseURL, ...testInfo.project.use });
  const admin = await ctx.newPage();
  await apiLogin(admin, baseURL!);
  const name = `semtorrent-${testInfo.project.name}`;
  await admin.request.post('/api/users', {
    headers: { origin: baseURL! },
    data: {
      name,
      password: 'senha-longa-123',
      can_upload: false,
      can_torrent: false,
      blocked_genres: [],
      blocked_collections: []
    }
  });
  await ctx.clearCookies();
  await apiLogin(admin, baseURL!, name, 'senha-longa-123');
  await admin.goto('/');
  await expect(admin.locator('.sidebar nav').getByRole('button', { name: 'Neste aparelho' })).toBeVisible();
  await expect(admin.locator('.sidebar nav').getByRole('button', { name: 'Torrents' })).toHaveCount(0);
  const add = await admin.request.post('/api/torrents', {
    headers: { origin: baseURL! },
    data: { magnet: 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567' }
  });
  expect(add.status()).toBe(403);
  await ctx.close();
});
