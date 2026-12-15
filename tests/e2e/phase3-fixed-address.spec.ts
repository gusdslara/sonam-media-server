import { expect, test } from '@playwright/test';
import { apiLogin, ensureOwner } from './helpers';

test.describe.configure({ mode: 'serial' });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

test('owner saves a fixed Cloudflare address; the token is never shown back', async ({
  page,
  baseURL
}, testInfo) => {
  await apiLogin(page, baseURL!);
  await page.goto('/');
  await page.getByRole('button', { name: 'Configurações' }).first().click();
  await page.getByText('Quero um endereço fixo').click();
  await page.getByLabel('Endereço público').fill('casa.exemplo.com.br');
  await page.getByLabel('Token do túnel').fill('cloudflared service install eyJhIjoidGVzdGUifQ');
  await page.getByRole('button', { name: 'Salvar endereço fixo' }).click();
  await expect(page.getByText('Endereço fixo: https://casa.exemplo.com.br')).toBeVisible();
  await expect(page.getByLabel('Token do túnel')).toHaveValue('');
  const settings = await (await page.request.get('/api/settings')).json();
  expect(JSON.stringify(settings)).not.toContain('eyJhIjoidGVzdGUifQ');
  expect(settings.tunnel.named).toBe(true);
  await page.getByText('Endereço fixo: https://casa.exemplo.com.br').scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('fixed.png') });
  await page.getByRole('button', { name: 'Voltar ao link rápido' }).click();
  await expect(page.getByText('Quero um endereço fixo')).toBeVisible();
});
