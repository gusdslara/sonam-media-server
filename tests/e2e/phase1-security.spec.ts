import { expect, test } from '@playwright/test';
import { apiLogin, ensureOwner, owner, wav } from './helpers';

test.describe.configure({ mode: 'serial' });

test.beforeEach(async ({ request, baseURL }) => {
  await ensureOwner(request, baseURL!);
});

test('devices list shows this device and another one can be signed out', async ({
  browser,
  baseURL
}, testInfo) => {
  const other = await browser.newContext({ baseURL, userAgent: 'Roku/DVP-14.0' });
  const otherPage = await other.newPage();
  await apiLogin(otherPage, baseURL!);

  const ctx = await browser.newContext({ baseURL, ...testInfo.project.use });
  const page = await ctx.newPage();
  await apiLogin(page, baseURL!);
  await page.goto('/');
  await page.locator('.profile-button, button[aria-label]').filter({ hasText: /^DD$/ }).first().click();
  await page.getByRole('button', { name: /Aparelhos, senha e espaço/ }).click();
  await expect(page.getByRole('heading', { name: 'Aparelhos e senha.' })).toBeVisible();
  await expect(page.locator('.device-list li', { hasText: 'este' })).toHaveCount(1);
  await expect(page.getByText('Você enviou')).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('security.png'), fullPage: true });

  await page.getByRole('button', { name: 'Desconectar Roku' }).first().click();
  await expect(page.getByRole('button', { name: 'Desconectar Roku' })).toHaveCount(0);
  const me = await otherPage.request.get('/api/me');
  expect(me.status()).toBe(401);
  await ctx.close();
  await other.close();
});

test('a file can be downloaded with its own name', async ({ browser, baseURL }, testInfo) => {
  const ctx = await browser.newContext({ baseURL, ...testInfo.project.use, acceptDownloads: true });
  const page = await ctx.newPage();
  await apiLogin(page, baseURL!);
  const name = `faixa-${testInfo.project.name}.wav`;
  const up = await page.request.post('/api/media', {
    headers: { origin: baseURL! },
    multipart: { file: { name, mimeType: 'audio/wav', buffer: wav() } }
  });
  expect(up.ok()).toBeTruthy();
  await page.goto('/');
  await page.getByRole('button', { name: /Músicas/ }).first().click();
  await page.getByRole('button', { name: 'Editar ' + name }).click();
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('link', { name: /Baixar como arquivo/ }).click()
  ]);
  expect(download.suggestedFilename()).toBe(name);
  await ctx.close();
});

test('changing the password keeps this device and signs out the others', async ({
  browser,
  baseURL
}, testInfo) => {
  const ctx = await browser.newContext({ baseURL });
  const page = await ctx.newPage();
  await apiLogin(page, baseURL!);
  const other = await browser.newContext({ baseURL });
  const otherPage = await other.newPage();
  await apiLogin(otherPage, baseURL!);

  const next = `nova-senha-${testInfo.project.name}-1`;
  await page.goto('/');
  await page.locator('button').filter({ hasText: /^DD$/ }).first().click();
  await page.getByRole('button', { name: /Aparelhos, senha e espaço/ }).click();
  await page.getByLabel('Senha atual').fill(owner.password);
  await page.getByLabel('Nova senha').fill(next);
  await page.getByRole('button', { name: /Trocar senha/ }).click();
  await expect(page.getByText(/Senha trocada/)).toBeVisible();
  expect((await otherPage.request.get('/api/me')).status()).toBe(401);
  expect((await page.request.get('/api/me')).status()).toBe(200);
  // Restore for the other tests/projects.
  const back = await page.request.post('/api/me/password', {
    headers: { origin: baseURL! },
    data: { current: next, new: owner.password }
  });
  expect(back.ok()).toBeTruthy();
  await ctx.close();
  await other.close();
});
