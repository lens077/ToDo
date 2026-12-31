// Refresh the four live marketing stills from the real Vite render.
// Synthetic project, anonymous browser, loopback only; never opens user data.
import { chromium } from '@playwright/test';
import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { extname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = resolve(root, 'apps/desktop/dist');
const files = resolve(root, 'web/public/screens');
const routes = [
  ['goal-normal', 'light', async (p) => p.locator('.goal-layout').waitFor()],
  ['inbox-list', 'light', async (p) => {
    await p.locator('.sidebar').getByRole('button', { name:/收件箱/ }).click();
    await p.getByTestId('reading-card').first().waitFor();
  }],
  ['reader-start', 'light', async (p) => {
    await p.locator('.sidebar').getByRole('button', { name:/收件箱/ }).click();
    await p.getByTestId('reading-card').filter({ hasText:'可持续的个人知识系统' }).locator('.reading-card__open').click();
    await p.getByTestId('reader-body').waitFor();
    await p.getByRole('button', { name:'从头开始' }).click();
  }],
  ['audit-dark', 'dark', async (p) => {
    await p.locator('.sidebar').getByRole('button', { name:/智能审计/ }).click();
    await p.locator('.intelligence-table tbody tr').first().waitFor();
  }],
];
const types = { '.html':'text/html;charset=utf-8', '.js':'text/javascript', '.css':'text/css', '.png':'image/png', '.woff2':'font/woff2' };
const server = createServer(async (request, response) => {
  try {
    const path = decodeURIComponent(new URL(request.url, 'http://localhost').pathname);
    const file = resolve(dir, '.' + (path === '/' ? '/index.html' : path));
    if (!file.startsWith(dir + '/')) throw Error('outside fixture');
    const body = await readFile(file);
    response.writeHead(200, {'Content-Type': types[extname(file)] ?? 'application/octet-stream'});
    response.end(body);
  } catch { response.writeHead(404); response.end(); }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
let browser;
try {
  browser = await chromium.launch({ headless:true });
  const origin = `http://127.0.0.1:${server.address().port}`;
  const images = [];
  for (const [name, colorScheme, prepare] of routes) {
    const context = await browser.newContext({viewport:{width:1280,height:860},deviceScaleFactor:1,colorScheme,
      locale:'zh-CN',timezoneId:'Asia/Shanghai',reducedMotion:'reduce',serviceWorkers:'block', permissions:[]});
    await context.addInitScript(() => localStorage.setItem('todo.app-settings.v1', JSON.stringify({clipboardImport:false,usageAnalytics:false,density:'normal'})));
    await context.route('**/*', (route) => {
      const url = new URL(route.request().url());
      return url.origin === origin && !url.pathname.startsWith('/api/') ? route.continue() : route.abort();
    });
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await page.goto(origin, { waitUntil:'networkidle' });
    await prepare(page);
    await page.evaluate(() => document.fonts.ready);
    const mark = await page.locator('.sidebar__brand-mark').evaluate(async (img) => {
      await img.decode();
      return new URL(img.currentSrc).pathname;
    });
    if (mark !== `/brand-mark-${colorScheme}.png` || errors.length) throw Error(`unverified ${name}: ${mark}; ${errors.join('; ')}`);
    images.push([name, await page.screenshot({type:'jpeg',quality:90,animations:'disabled',caret:'hide'})]);
    await context.close();
  }
  for (const [name, bytes] of images) {
    await writeFile(resolve(files, name + '.jpg'), bytes);
    console.log(name + '.jpg 1280×860: real App render / synthetic data');
  }
} finally {
  await browser?.close();
  server.closeAllConnections();
  await new Promise((r) => server.close(r));
}
