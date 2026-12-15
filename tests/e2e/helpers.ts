import { expect, type APIRequestContext, type Page } from '@playwright/test';

export const owner = { name: 'Dona da Casa', password: 'senha-de-teste-123' };

/** Creates the owner on a fresh server (idempotent across tests). */
export async function ensureOwner(request: APIRequestContext, baseURL: string) {
  const status = await (await request.get('/api/status')).json();
  if (!status.setup) return;
  const r = await request.post('/api/setup', {
    headers: { origin: baseURL },
    data: { ...owner, setup_token: null }
  });
  expect(r.ok()).toBeTruthy();
}

export async function signIn(page: Page, name = owner.name, password = owner.password) {
  await page.goto('/');
  await page.getByLabel(/nome/i).first().fill(name);
  await page.getByPlaceholder('Sua senha').fill(password);
  await page.getByRole('button', { name: 'Entrar', exact: true }).click();
  await expect(page.getByText('Entre na sua coleção.')).toHaveCount(0);
}

/** Minimal valid WAV (sniffed as audio by the server). */
export function wav(bytes = 2000): Buffer {
  const data = Buffer.alloc(bytes);
  const h = Buffer.alloc(44);
  h.write('RIFF', 0);
  h.writeUInt32LE(36 + bytes, 4);
  h.write('WAVEfmt ', 8);
  h.writeUInt32LE(16, 16);
  h.writeUInt16LE(1, 20);
  h.writeUInt16LE(1, 22);
  h.writeUInt32LE(8000, 24);
  h.writeUInt32LE(8000, 28);
  h.writeUInt16LE(1, 32);
  h.writeUInt16LE(8, 34);
  h.write('data', 36);
  h.writeUInt32LE(bytes, 40);
  return Buffer.concat([h, data]);
}

/** Signs in through the API (cookie stored in the page's context). */
export async function apiLogin(page: Page, baseURL: string, name = owner.name, password = owner.password) {
  const r = await page.request.post('/api/login', {
    headers: { origin: baseURL },
    data: { name, password }
  });
  expect(r.ok()).toBeTruthy();
}
