import { expect, test } from '@playwright/test';
import { apiLogin, ensureOwner, wav } from './helpers';

test.describe.configure({ mode: 'serial' });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

test('a deleted file waits in the trash and comes back', async ({ page, baseURL }, testInfo) => {
  await apiLogin(page, baseURL!);
  const name = `lixeira-${testInfo.project.name}.wav`;
  const up = await page.request.post('/api/media', {
    headers: { origin: baseURL! },
    multipart: { file: { name, mimeType: 'audio/wav', buffer: wav() } }
  });
  expect(up.ok()).toBeTruthy();
  await page.goto('/');
  await page.locator('.sidebar nav').getByRole('button', { name: 'Músicas' }).click();
  await page.getByRole('button', { name: 'Editar ' + name }).click();
  await page.getByRole('button', { name: /Excluir arquivo/ }).click();
  await expect(page.getByRole('heading', { name: 'Mover para a lixeira?' })).toBeVisible();
  await page.getByRole('button', { name: /^Mover para a lixeira/ }).click();
  await expect(page.getByText('Arquivo movido para a lixeira')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Editar ' + name })).toHaveCount(0);

  await page.getByRole('button', { name: 'Meu perfil' }).click();
  await page.getByRole('button', { name: 'Lixeira', exact: true }).click();
  const row = page.locator('.trash-list li', { hasText: name });
  await expect(row).toContainText('30 dias para apagar');
  await page.screenshot({ path: testInfo.outputPath('trash.png'), fullPage: true });
  await row.getByRole('button', { name: 'Restaurar' }).click();
  await expect(page.getByText(`${name} voltou para a biblioteca`)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Editar ' + name })).toBeVisible();
});

test('guided backup downloads the database', async ({ page, baseURL }, testInfo) => {
  await apiLogin(page, baseURL!);
  await page.goto('/');
  await page.getByRole('button', { name: 'Meu perfil' }).click();
  await page.getByRole('button', { name: 'Backup guiado' }).click();
  await expect(page.getByRole('heading', { name: /três passos/ })).toBeVisible();
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('link', { name: /Baixar cópia do banco/ }).click()
  ]);
  expect(download.suggestedFilename()).toMatch(/^sonam-banco-\d{4}-\d{2}-\d{2}\.sqlite3$/);
  await expect(page.getByText(/Última cópia:/)).toBeVisible({ timeout: 5000 });
  await page.screenshot({ path: testInfo.outputPath('backup.png'), fullPage: true });
});
