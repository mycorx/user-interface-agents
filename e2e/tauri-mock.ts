// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

import type { Page } from '@playwright/test';

// The UI talks to Rust only through Tauri's `invoke` and events. This stands in
// for `window.__TAURI_INTERNALS__` so the built pages run in a plain browser.
// Nothing here calls a real provider or the real backend.

export type Handlers = Record<string, unknown | ((args: Record<string, unknown>) => unknown)>;

// What the app asks for as it starts. A test overrides only what it is about.
const DEFAULTS: Handlers = {
  get_engine: 'openai',
  get_saved_engine: 'openai',
  get_capture_enabled: true,
  get_connection_wanted: true,
  get_text_turn_support: { support: 'supported', reason: null },
  get_ui_settings: { theme: 'dark', accent: null, glass_tint: null },
  get_update_status: { current_version: '0.0.0-test', status: { status: 'idle' } },
  get_model: '',
  get_active_persona_avatar_path: null,
  get_history: { turns: [] },
  list_mcp_local_servers: [],
  list_mcp_remote_servers: [],
  list_mcp_server_health: {},
  place_hud_window: { x: 0, y: 0 },
  'plugin:window|outer_position': { type: 'Physical', x: 0, y: 0 },
  'plugin:window|outer_size': { type: 'Physical', width: 480, height: 240 },
  'plugin:window|inner_size': { type: 'Physical', width: 480, height: 240 },
  'plugin:window|scale_factor': 1,
};

export type Mock = {
  /** Every invoke so far, in order, as `{ cmd, args }`. */
  calls: () => Promise<{ cmd: string; args: Record<string, unknown> }[]>;
  /** Delivers a Tauri event to every listener the page registered for it. */
  emit: (event: string, payload: unknown) => Promise<void>;
};

export async function installTauriMock(page: Page, overrides: Handlers = {}): Promise<Mock> {
  const table = { ...DEFAULTS, ...overrides };
  await page.exposeFunction('__tauriHandle', (cmd: string, args: Record<string, unknown>) => {
    const h = table[cmd];
    return typeof h === 'function' ? h(args) : (h ?? null);
  });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    w.__calls = [];
    w.__listeners = [] as { event: string; id: number }[];
    let next = 1;
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
    w.__TAURI_INTERNALS__ = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { windowLabel: 'main', label: 'main' },
      },
      convertFileSrc: (p: string) => p,
      transformCallback: (cb: (v: unknown) => void) => {
        const id = next++;
        w[`_${id}`] = cb;
        return id;
      },
      unregisterCallback: () => {},
      invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
        w.__calls.push({ cmd, args });
        if (cmd === 'plugin:event|listen') {
          w.__listeners.push({ event: args.event, id: args.handler });
          return args.handler;
        }
        return w.__tauriHandle(cmd, args);
      },
    };
  });
  return {
    calls: () => page.evaluate(() => (window as any).__calls),
    emit: (event, payload) =>
      page.evaluate(
        ([e, p]) => {
          const w = window as any;
          for (const l of w.__listeners.filter((x: any) => x.event === e)) {
            w[`_${l.id}`]({ event: e, id: l.id, payload: p });
          }
        },
        [event, payload] as const
      ),
  };
}
