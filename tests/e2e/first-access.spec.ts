import { expect, test } from '@playwright/test';
import { ensureOwner, owner } from './helpers';

// Runs in order on one disposable server: the first project creates the owner.
test.describe.configure({ mode: 'serial' });


test('first screen creates the owner from the server machine', async ({ page, request, baseURL }) => {
  const status = await (await request.get('/api/status')).json();
  await page.goto('/');
  if (status.setup) {
    await expect(page.getByText('Sua casa começa aqui.')).toBeVisible();
    // On the server itself (loopback) no setup key is asked.
    await expect(page.locator('.setup-key-box')).toHaveCount(0);
    await page.getByLabel(/nome/i).first().fill(owner.name);
    await page.getByPlaceholder('Pelo menos 10 caracteres').fill(owner.password);
    await page.getByRole('button', { name: /Criar minha casa/ }).click();
  } else {
    await page.getByLabel(/nome/i).first().fill(owner.name);
    await page.getByPlaceholder('Sua senha').fill(owner.password);
    await page.getByRole('button', { name: 'Entrar', exact: true }).click();
  }
  await expect(page.getByText('Sua casa começa aqui.')).toHaveCount(0);
  await expect(page.getByText('Entre na sua coleção.')).toHaveCount(0);
  await ensureOwner(request, baseURL!);
});

test('unknown Host header is refused (DNS rebinding)', async ({ request }) => {
  const r = await request.get('/api/status', { headers: { host: 'attacker.test' } });
  expect(r.status()).toBe(403);
});

test('no horizontal scroll on the login screen', async ({ browser, baseURL }) => {
  const ctx = await browser.newContext({ baseURL });
  const page = await ctx.newPage();
  await page.goto('/');
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth
  );
  expect(overflow).toBeLessThanOrEqual(0);
  await ctx.close();
});
