import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { apiLogin, ensureOwner } from './helpers';

test.describe.configure({ mode: 'serial' });
test.use({ launchOptions: { args: ['--autoplay-policy=no-user-gesture-required'] } });
test.beforeEach(async ({ request, baseURL }) => ensureOwner(request, baseURL!));

const video = (p: Page) => p.locator('.viewer video');
const time = (p: Page) => video(p).evaluate((v: HTMLVideoElement) => v.currentTime);

test('two screens stay in sync: seek, play and pause', async ({ browser, baseURL }, testInfo) => {
  const a = await (await browser.newContext({ baseURL, ...testInfo.project.use })).newPage();
  const b = await (await browser.newContext({ baseURL, ...testInfo.project.use })).newPage();
  await apiLogin(a, baseURL!);
  await apiLogin(b, baseURL!);
  const name = `sessao-${testInfo.project.name}.webm`;
  const up = await a.request.post('/api/media', {
    headers: { origin: baseURL! },
    multipart: {
      file: { name, mimeType: 'video/webm', buffer: readFileSync(join(process.cwd(), 'tests/e2e/fixtures/clip.webm')) }
    }
  });
  expect(up.ok()).toBeTruthy();

  await a.goto('/');
  await a.getByRole('button', { name: 'Abrir ' + name }).first().click();
  await expect(video(a)).toBeVisible();
  await video(a).evaluate((v: HTMLVideoElement) => new Promise((r) => (v.readyState >= 1 ? r(0) : (v.onloadedmetadata = r))));
  await a.getByRole('button', { name: /Assistir junto/ }).click();
  const bar = a.locator('.party-bar');
  await expect(bar).toContainText(/Sala [A-Z0-9]{6}/);
  const code = (await bar.locator('strong').first().innerText()).replace('Sala ', '');

  await b.goto(`/?party=${code}`);
  await expect(video(b)).toBeVisible();
  await expect(bar).toContainText('2 pessoas');
  await expect(b.locator('.party-bar')).toContainText('2 pessoas');

  // A jumps to 8 s: B follows.
  await video(a).evaluate((v: HTMLVideoElement) => (v.currentTime = 8));
  await expect.poll(() => time(b), { timeout: 10_000 }).toBeGreaterThan(7.4);
  expect(Math.abs((await time(b)) - 8)).toBeLessThan(1);

  // A plays: both run, less than 1 s apart.
  await video(a).evaluate((v: HTMLVideoElement) => v.play());
  await expect.poll(() => video(b).evaluate((v: HTMLVideoElement) => !v.paused), { timeout: 10_000 }).toBe(true);
  await a.waitForTimeout(1500);
  const [ta, tb] = await Promise.all([time(a), time(b)]);
  expect(Math.abs(ta - tb)).toBeLessThan(1);
  await a.screenshot({ path: testInfo.outputPath('party.png') });

  // B pauses: A pauses.
  await video(b).evaluate((v: HTMLVideoElement) => v.pause());
  await expect.poll(() => video(a).evaluate((v: HTMLVideoElement) => v.paused), { timeout: 10_000 }).toBe(true);

  await b.getByRole('button', { name: 'Sair da sala' }).click();
  await expect(bar).toContainText('1 pessoa');
});
