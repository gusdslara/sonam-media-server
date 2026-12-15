import { defineConfig, devices } from '@playwright/test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Disposable library for every run: never touches real data.
const data = mkdtempSync(join(tmpdir(), 'sonam-e2e-'));
const port = 18196;
const bin = process.platform === 'win32' ? 'sonam-server.exe' : 'sonam-server';

export default defineConfig({
  testDir: 'tests/e2e',
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  use: { baseURL: `http://127.0.0.1:${port}`, trace: 'retain-on-failure' },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Chrome'] } },
    { name: 'mobile', use: { ...devices['Pixel 7'] } }
  ],
  webServer: {
    command: `cargo build --manifest-path server/Cargo.toml && ./server/target/debug/${bin}`,
    url: `http://127.0.0.1:${port}/api/status`,
    timeout: 600_000,
    reuseExistingServer: false,
    env: {
      SONAM_DATA: data,
      SONAM_BIND: `127.0.0.1:${port}`,
      SONAM_PORT80: 'off',
      SONAM_SETUP_TOKEN: 'e2e-setup-key-0123456789',
      // Every test signs in from 127.0.0.1; the default limit (8/min) is for people.
      SONAM_LOGIN_ATTEMPTS: '1000',
      SONAM_CLOUDFLARED: join(process.cwd(), 'tests/e2e/fake-cloudflared.sh'),
      // Torrents: no DHT, so tests never reach the internet.
      SONAM_TORRENT_DHT: 'off',
      SONAM_TUNNEL_PORT: String(port + 1)
    }
  }
});
