import { expect, test, type Page } from '@playwright/test';
import type { ReadingArticleDetail } from '../src/lib/reading';

function article(id: string, status: 'pending' | 'ok' | 'failed'): ReadingArticleDetail {
  const ok = status === 'ok';
  return {
    id, url: `https://mp.weixin.qq.com/s/fixture-${id}`,
    title: ok ? `Parsed title ${id}` : 'mp.weixin.qq.com',
    site_name: ok ? 'Fixture publisher' : '', byline: null,
    excerpt: ok ? `First-open body ${id}` : '', cover_path: null,
    word_count: ok ? 1400 : 0, reading_minutes: ok ? 4 : 1,
    added_at: 123456789, last_opened_at: null, progress_percent: 0,
    progress_anchor: null, read_at: null, annotation_count: 0,
    parse_status: status, parse_error: status === 'failed' ? 'Fixture fetch failed' : '',
    updated_at: null, kind: 'article',
    content_html: ok ? `<p>First-open body ${id}</p><p>Second paragraph ${id}</p>` : '',
    markdown: null, image_dir: '', annotations: [],
    context: { saved_reason: '', focus_questions: '', revisit_condition: '', personal_notes: '',
      revisit_type: 'NONE', parse_status: status, project_links: [], task_links: [] },
  };
}

interface ShareHarness {
  share(id: string): void;
  complete(id: string, status: 'ok' | 'failed', notify?: boolean): void;
  holdNextRead(): void;
  pendingReads(): number[];
  releaseRead(id: number): void;
  listeners(): number;
  reads(): number;
}

declare global { interface Window { __shareFixture: ShareHarness } }

async function installBridge(page: Page, cold = false, hold = false) {
  await page.addInitScript(({ articles, terminal, cold, hold }) => {
    const disk = new Map(articles.map(item => [item.id, item]));
    let pendingShare: { id: string; url: string; error: null } | null = cold
      ? { id: 'a', url: articles[0].url, error: null } : null;
    let nextRead = 0;
    let holdRead = hold;
    let callbackSeq = 0;
    const callbacks = new Map<number, (value: unknown) => void>();
    const listeners = new Map<string, Set<number>>();
    const pending = new Map<number, { value: ReadingArticleDetail; resolve: (value: ReadingArticleDetail) => void }>();
    const unregisterCallback = (id: number) => { callbacks.delete(id); };
    const unregisterListener = (event: string, id: number) => {
      listeners.get(event)?.delete(id);
      unregisterCallback(id);
    };
    const runCallback = (id: number, value: unknown) => { callbacks.get(id)?.(value); };
    const emit = (event: string, payload: unknown) => {
      for (const id of listeners.get(event) ?? []) runCallback(id, { event, id, payload: structuredClone(payload) });
    };
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { windowLabel: 'main', label: 'main' },
        },
        callbacks, unregisterCallback, runCallback,
        transformCallback(callback: (value: unknown) => void, once = false) {
          const id = ++callbackSeq;
          callbacks.set(id, (value) => { if (once) unregisterCallback(id); callback(value); });
          return id;
        },
        async invoke(command: string, args: Record<string, unknown> = {}) {
          switch (command) {
            case 'desktop_status': return { startup_ms: 1, shortcut_status: { status: 'registered' } };
            case 'capture_list': return [];
            case 'snapshot': return null;
            case 'reading_resume_pending': return 0;
            case 'reading_take_share_open': {
              const payload = pendingShare;
              pendingShare = null;
              return payload;
            }
            case 'reading_list': return [...disk.values()].map(({content_html: _h, markdown: _m, image_dir: _i, annotations: _a, ...rest}) => structuredClone(rest));
            case 'reading_get': {
              const id = ++nextRead;
              const value = structuredClone(disk.get(String(args.id))!);
              if (!holdRead) return value;
              holdRead = false;
              return new Promise<ReadingArticleDetail>((resolve) => pending.set(id, { resolve, value }));
            }
            case 'plugin:event|listen': {
              const event = String(args.event);
              const id = Number(args.handler);
              const ids = listeners.get(event) ?? new Set<number>();
              ids.add(id);
              listeners.set(event, ids);
              return id;
            }
            case 'plugin:event|unlisten': unregisterListener(String(args.event), Number(args.eventId ?? args.id)); return null;
            case 'plugin:event|emit': emit(String(args.event), args.payload); return null;
            default: throw new Error(`Unexpected command ${command}`);
          }
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener },
    });
    window.__shareFixture = {
      share(id) {
        const item = disk.get(id)!;
        pendingShare = { id, url: item.url, error: null };
        emit('reading://share-open', pendingShare);
      },
      complete(id, status, notify = true) {
        disk.set(id, structuredClone(terminal.find(item => item.id === id && item.parse_status === status)!));
        if (notify) emit('reading://parsed', { id, status, error: status === 'failed' ? 'Fixture fetch failed' : null });
      },
      holdNextRead() { holdRead = true; },
      pendingReads() { return [...pending.keys()]; },
      releaseRead(id) {
        const read = pending.get(id);
        if (!read) throw new Error('Read not pending');
        pending.delete(id); read.resolve(read.value);
      },
      listeners() { return listeners.get('reading://parsed')?.size ?? 0; },
      reads() { return nextRead; },
    };
  }, {
    articles: [article('a', 'pending'), article('b', 'pending')],
    terminal: [article('a', 'ok'), article('b', 'ok'), article('a', 'failed')],
    cold, hold,
  });
}

test.use({ viewport: { width: 430, height: 932 }, isMobile: true, hasTouch: true });

test('cold share-open renders the async body on its first entry', async ({ page }) => {
  await installBridge(page, true);
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'mp.weixin.qq.com', level: 1 })).toBeVisible();
  await page.evaluate(() => window.__shareFixture.complete('a', 'ok'));
  await expect(page.getByRole('heading', { name: 'Parsed title a', level: 1 })).toBeVisible();
  await expect(page.getByTestId('reader-body')).toContainText('First-open body a');
  await expect(page.getByTestId('reader-body').locator('p')).toHaveCount(2);
});

test('a terminal parse event racing the first pending get wins', async ({ page }) => {
  await installBridge(page, true, true);
  await page.goto('/');
  await expect.poll(() => page.evaluate(() => window.__shareFixture.pendingReads())).toContain(1);
  await page.evaluate(() => window.__shareFixture.complete('a', 'ok'));
  await expect(page.getByTestId('reader-body')).toContainText('First-open body a');
  await page.evaluate(() => window.__shareFixture.releaseRead(1));
  await expect(page.getByRole('heading', { name: 'Parsed title a', level: 1 })).toBeVisible();
  await expect(page.getByTestId('reader-body')).toContainText('First-open body a');
});

test('a stale previous opening cannot overwrite the next warm shared article', async ({ page }) => {
  await installBridge(page, true, true);
  await page.goto('/');
  await expect.poll(() => page.evaluate(() => window.__shareFixture.pendingReads())).toContain(1);
  await page.evaluate(() => {
    window.__shareFixture.complete('b', 'ok');
    window.__shareFixture.share('b');
  });
  await expect(page.getByTestId('reader-body')).toContainText('First-open body b');
  await page.evaluate(() => window.__shareFixture.releaseRead(1));
  await expect(page.getByRole('heading', { name: 'Parsed title b', level: 1 })).toBeVisible();
  await expect(page.getByTestId('reader-body')).toContainText('First-open body b');
});

test('lost parse notification reconciles the pending reader without re-entering', async ({ page }) => {
  await installBridge(page, true);
  await page.goto('/');
  await expect(page.getByRole('status').filter({hasText: '正在解析文章正文'})).toBeVisible();
  await page.evaluate(() => window.__shareFixture.complete('a', 'ok', false));
  await expect(page.getByTestId('reader-body')).toContainText('First-open body a', { timeout: 8000 });
  const reads = await page.evaluate(() => window.__shareFixture.reads());
  await page.waitForTimeout(2500);
  expect(await page.evaluate(() => window.__shareFixture.reads())).toBe(reads);
});

test('terminal failure is explicit, never a blank page', async ({ page }) => {
  await installBridge(page, true);
  await page.goto('/');
  await expect(page.getByRole('status').filter({hasText: '正在解析文章正文'})).toBeVisible();
  await page.evaluate(() => window.__shareFixture.complete('a', 'failed'));
  await expect(page.getByRole('alert').filter({ hasText: '正文解析失败，链接已保留' })).toBeVisible();
  await expect(page.getByRole('button', { name: '重新解析' })).toBeVisible();
});

test('pending reconciliation does not discard the current unsaved context draft', async ({ page }) => {
  await installBridge(page, true);
  await page.goto('/');
  await expect(page.getByRole('status').filter({ hasText: '正在解析文章正文' })).toBeVisible();
  const reads = await page.evaluate(() => window.__shareFixture.reads());
  await page.getByRole('button', { name: '阅读上下文' }).click();
  const draft = page.getByRole('textbox', { name: '收藏原因' });
  await draft.fill('Keep this draft while parsing');
  await expect.poll(() => page.evaluate(() => window.__shareFixture.reads())).toBeGreaterThan(reads);
  await expect(draft).toHaveValue('Keep this draft while parsing');
});
