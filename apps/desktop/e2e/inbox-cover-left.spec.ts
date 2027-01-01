import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import type { ReadingArticle } from '../src/lib/reading';

const longTitle = '在桌面、平板和手机中保持文章标题、来源、保存时间、阅读进度及卡片操作的稳定视觉层级。这是一篇长标题文章，用来检查封面是否会挤出内容。';
const fixture = (id: string, cover_path: string | null): ReadingArticle => ({
  id, cover_path, title: longTitle, url: 'https://example.test/article',
  site_name: '测试来源', byline: null, excerpt: '', word_count: 100,
  reading_minutes: 1, added_at: 1735689600000, last_opened_at: null,
  progress_percent: 42, progress_anchor: null, read_at: null,
  annotation_count: 0, parse_status: 'ok', parse_error: '', kind: 'article', updated_at: null,
});

interface CoverFixture {
  change: (id: string, path: string | null) => void;
  converted: string[];
}
declare global {
  interface Window { __coverFixture: CoverFixture }
}

async function installFixture(page: Page, compact: boolean) {
  await page.addInitScript(({ items, compact }) => {
    localStorage.setItem('virgo.reading.library-view.v1', JSON.stringify({ layout: compact ? 'grid' : 'list', density: compact ? 'compact' : 'comfortable' }));
    const records = new Map(items.map(item => [item.id, item]));
    const callbacks = new Map<number, (value: unknown) => void>();
    const listeners = new Map<string, Set<number>>();
    const converted: string[] = [];
    let seq = 0;
    const unregisterCallback = (id: number) => callbacks.delete(id);
    const unregisterListener = (event: string, id: number) => {
      listeners.get(event)?.delete(id);
      unregisterCallback(id);
    };
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
        callbacks, unregisterCallback,
        transformCallback(callback: (value: unknown) => void) {
          const id = ++seq; callbacks.set(id, callback); return id;
        },
        convertFileSrc(path: string) {
          converted.push(path);
          return location.origin + '/__cover-fixture/' + encodeURIComponent(path);
        },
        async invoke(command: string, args: Record<string, unknown> = {}) {
          switch (command) {
            case 'desktop_status': return { startup_ms: 1, shortcut_status: { status: 'registered' } };
            case 'reading_list': return structuredClone([...records.values()]);
            case 'reading_network_online': return true;
            case 'reading_change_shelves': case 'capture_list': return [];
            case 'reading_resume_pending': return 0;
            case 'plugin:event|listen': {
              const id = Number(args.handler);
              const event = String(args.event);
              if (!listeners.has(event)) listeners.set(event, new Set());
              listeners.get(event)!.add(id);
              return ++seq;
            }
            case 'plugin:event|unlisten': return null;
            default: return null;
          }
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener },
    });
    window.__coverFixture = {
      converted,
      change(id, path) {
        const item = records.get(id)!;
        records.set(id, { ...item, cover_path: path });
        for (const callback of listeners.get('reading://parsed') ?? [])
          callbacks.get(callback)?.({ event: 'reading://parsed', id: callback, payload: { id, status: 'ok', error: null } });
      },
    };
  }, { compact, items: [
    fixture('valid', '/local/valid.png'),
    fixture('none', null),
    fixture('broken', '/local/broken.png'),
    fixture('slow', '/local/slow.png'),
  ] });
}

for (const width of [320, 390, 768, 1440]) for (const compact of [false, true]) test('inbox cover is a decoded left thumbnail only: ' + width + (compact ? ' compact grid dark' : ' comfortable list light'), async ({ page }, info) => {
  await page.setViewportSize({ width, height: 900 });
  await page.emulateMedia({ colorScheme: compact ? 'dark' : 'light' });
  await installFixture(page, compact);
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve });
  // Actual repository image used only as a synthetic IPC cover fixture.
  const jpeg = readFileSync(new URL('../../../web/public/screens/audit-dark.jpg', import.meta.url));
  await page.route('**/__cover-fixture/**', async route => {
    const path = decodeURIComponent(route.request().url());
    if (path.endsWith('slow.png')) await pending;
    await route.fulfill(path.endsWith('broken.png')
      ? { status: 200, contentType: 'image/png', body: 'not a valid image' }
      : { status: 200, contentType: 'image/jpeg', body: jpeg });
  });
  await page.goto('/');
  const card = (id: string) => page.locator('[data-article="' + id + '"]');
  const image = (id: string) => card(id).locator('.r6-cover');
  const geometry = (id: string) => card(id).locator('.r6-read').evaluate(el => {
    const button = el.getBoundingClientRect();
    const title = el.querySelector('strong')!.getBoundingClientRect();
    const meta = el.querySelector('.r6-read-copy > span')!.getBoundingClientRect();
    return {
      x: title.left - button.left, y: title.top - button.top, width: title.width,
      height: title.height, metaX: meta.left - button.left, metaY: meta.top - button.top,
      metaWidth: meta.width, font: getComputedStyle(el.querySelector('strong')!).fontSize,
    };
  });
  await expect(page.getByTestId('reading-card')).toHaveCount(4);
  await expect(image('valid')).toBeVisible();
  await expect(image('broken')).toHaveCount(0);
  await expect(image('none')).toHaveCount(0);
  await expect(image('slow')).toBeHidden();
  // Compare against the actual pre-change DOM shape: title/meta were direct
  // grid children. The wrapper's display:contents must preserve that geometry.
  const originalGeometry = await card('none').locator('.r6-read').evaluate(el => {
    const wrapper = el.querySelector('.r6-read-copy')!;
    const children = [...wrapper.childNodes];
    wrapper.replaceWith(...children);
    const button = el.getBoundingClientRect();
    const title = el.querySelector('strong')!.getBoundingClientRect();
    const meta = el.querySelector('span')!.getBoundingClientRect();
    const baseline = { x: title.left-button.left, y: title.top-button.top, width:title.width,
      height:title.height, metaX:meta.left-button.left, metaY:meta.top-button.top, metaWidth:meta.width,
      font:getComputedStyle(el.querySelector('strong')!).fontSize };
    el.insertBefore(wrapper, children[0]);
    wrapper.append(...children);
    return baseline;
  });
  expect(await geometry('none')).toEqual(originalGeometry);
  // Columns can differ by one browser subpixel in a responsive grid.
  const expectSameTextGeometry = async (id: string) => {
    const actual = await geometry(id), expected = await geometry('none');
    expect(actual.font).toBe(expected.font);
    for (const key of ['x', 'y', 'width', 'height', 'metaX', 'metaY', 'metaWidth'] as const)
      expect(Math.abs(actual[key] - expected[key])).toBeLessThan(0.05);
  };
  await expectSameTextGeometry('broken');
  await expectSameTextGeometry('slow');
  const cover = (await image('valid').boundingBox())!;
  const text = (await card('valid').locator('strong').boundingBox())!;
  expect(cover.x + cover.width).toBeLessThanOrEqual(text.x);
  expect(await image('valid').evaluate(img => (img as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
  await expect(card('valid').getByRole('button', { name: '阅读：' + longTitle })).toBeVisible();
  await expect(card('broken').getByRole('button', { name: '阅读：' + longTitle })).toContainText('阅读中 42%');
  release();
  await expect(image('slow')).toBeVisible();

  // A reparse can change the same article's local cover: discard the old
  // decoded image, restore the exact no-cover geometry, then allow new data.
  await page.evaluate(() => window.__coverFixture.change('valid', '/local/broken.png'));
  await expect(image('valid')).toHaveCount(0);
  await expectSameTextGeometry('valid');
  await page.evaluate(() => window.__coverFixture.change('valid', '/local/reparsed.png'));
  await expect(image('valid')).toBeVisible();
  expect(await page.evaluate(() => window.__coverFixture.converted)).toContain('/local/reparsed.png');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  await expect(card('valid').getByRole('button', { name: '打开', exact: true })).toBeVisible();
  await card('valid').screenshot({ path: info.outputPath('cover-left-' + width + (compact ? '-grid-dark' : '-list-light') + '.png') });
});
