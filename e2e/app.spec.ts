// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

import { expect, test } from '@playwright/test';
import { installTauriMock } from './tauri-mock';

test.describe('HUD', () => {
  test('follows the session state and toggles the microphone', async ({ page }) => {
    const mock = await installTauriMock(page);
    await page.goto('/index.html');

    await mock.emit('uia://state', { state: 'Listening', hearing: true });
    const status = page.locator('.hud-status');
    await expect(status).toContainText('Listening');
    await expect(status).not.toHaveClass(/speaking/);

    await mock.emit('uia://state', { state: 'Speaking', hearing: true });
    await expect(status).toHaveClass(/speaking/);

    await page.getByRole('button', { name: 'Mute microphone' }).click();
    await expect(page.getByRole('button', { name: 'Unmute microphone' })).toBeVisible();
    expect(await mock.calls()).toContainEqual({
      cmd: 'set_capture_enabled',
      args: { enabled: false },
    });
  });

  test('says it is not listening while the session cannot hear', async ({ page }) => {
    const mock = await installTauriMock(page);
    await page.goto('/index.html');
    await mock.emit('uia://state', { state: 'Connecting', hearing: false });
    await expect(page.locator('.hud-status')).toContainText('not listening');
  });
});

test.describe('Settings', () => {
  test('opens from the HUD and switches tabs', async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/index.html');
    await page.getByRole('button', { name: 'Settings' }).click();

    const tabs = page.getByRole('tab');
    await expect(tabs).toHaveText(['General', 'Visual', 'Audio', 'Providers', 'MCP']);
    await expect(page.getByRole('tab', { name: 'General' })).toHaveAttribute('aria-selected', 'true');

    await page.getByRole('tab', { name: 'Visual' }).click();
    await expect(page.getByRole('tab', { name: 'Visual' })).toHaveAttribute('aria-selected', 'true');
    await expect(page.getByRole('tab', { name: 'General' })).toHaveAttribute('aria-selected', 'false');
  });

  test('the light theme previews at once and is saved with Save', async ({ page }) => {
    const mock = await installTauriMock(page);
    await page.goto('/index.html');
    await page.getByRole('button', { name: 'Settings' }).click();
    await page.getByRole('tab', { name: 'Visual' }).click();

    await expect(page.locator('.deck')).not.toHaveClass(/light-mode/);
    const light = page.getByRole('radio', { name: 'Light' });
    await light.click();

    await expect(light).toHaveClass(/active/);
    await expect(page.locator('.deck')).toHaveClass(/light-mode/);
    expect((await mock.calls()).some((c) => c.cmd === 'set_ui_settings')).toBe(false);

    await page.getByRole('button', { name: 'Save' }).click();
    await expect
      .poll(async () => (await mock.calls()).find((c) => c.cmd === 'set_ui_settings')?.args)
      .toEqual({ settings: { theme: 'light', accent: '#6ea8fe', glass_tint: 'rim' } });
  });

  test('the MCP tab lists local and remote servers', async ({ page }) => {
    await installTauriMock(page, {
      list_mcp_local_servers: [{ name: 'clock', version: '1.2.0', enabled: true }],
      list_mcp_remote_servers: [
        {
          name: 'weather',
          url: 'https://weather.example/mcp',
          header_name: null,
          has_header: false,
          enabled: false,
          declared_name: 'Weather',
          declared_version: '0.3.0',
          tools: [{ name: 'forecast', description: 'Forecast for a city' }],
        },
      ],
    });
    await page.goto('/index.html');
    await page.getByRole('button', { name: 'Settings' }).click();
    await page.getByRole('tab', { name: 'MCP' }).click();

    const rows = page.locator('tbody tr');
    await expect(rows.filter({ hasText: 'clock' })).toHaveCount(1);
    await expect(rows.filter({ hasText: 'weather' })).toHaveCount(1);
  });
});
