import { expect, test } from '@playwright/test';

test('reading network settings default, validation, persistence and responsive layout', async ({ page }, info) => {
  for (const width of [1440, 768, 390]) {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
    await page.goto('/');
    await page.getByRole('button', { name: width < 720 ? '我的' : '设置', exact: true }).click();
    const group = page.getByRole('region', { name: '文章解析' });
    const timeout = group.getByLabel('超时（秒）');
    const fallback = group.getByRole('switch', { name: '直连超时后使用代理' });
    const save = group.getByRole('button', { name: '保存解析设置' });
    await expect(save).toBeEnabled();
    if (width === 1440) {
      await expect(timeout).toHaveValue('10');
      await expect(fallback).not.toBeChecked();
      await expect(group.getByLabel('本机 HTTP 代理')).toHaveValue('http://127.0.0.1:7890');
      await fallback.check();
      await timeout.fill('0');
      await save.click();
      await expect(group.getByRole('alert')).toContainText('1–120');
      await timeout.fill('10');
      await group.getByLabel('本机 HTTP 代理').fill('http://user:secret@127.0.0.1:7890');
      await save.click();
      await expect(group.getByRole('alert')).toContainText('不含账号密码');
      await group.getByLabel('本机 HTTP 代理').fill('http://127.0.0.1:7890');
      await timeout.fill('5');
      await save.click();
      await expect(group.getByRole('status')).toContainText('已保存');
    } else {
      await expect(timeout).toHaveValue('5');
      await expect(fallback).toBeChecked();
      await expect(group.getByLabel('本机 HTTP 代理')).toHaveValue('http://127.0.0.1:7890');
    }
    await group.scrollIntoViewIfNeeded();
    expect(await group.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await group.screenshot({ path: info.outputPath(`reading-network-${width}.png`) });
  }
  const settings = await page.evaluate(() => JSON.parse(localStorage.getItem('todo.reading-network-preview.v1') ?? '{}'));
  expect(settings).toEqual({ timeout_secs: 5, proxy_on_timeout: true, proxy_url: 'http://127.0.0.1:7890' });
  const group = page.getByRole('region', { name: '文章解析' });
  await group.getByRole('button', { name: '清空代理地址' }).click();
  await group.getByRole('button', { name: '保存解析设置' }).click();
  await expect(group.getByRole('status')).toContainText('已保存');
  await page.reload();
  await page.getByRole('button', { name: '我的', exact: true }).click();
  await expect(page.getByLabel('本机 HTTP 代理')).toHaveValue('');
  await expect(page.getByLabel('超时（秒）')).toHaveValue('5');
  await expect(page.getByRole('button', { name: '清空代理地址' })).toBeDisabled();
});

test('reading network settings use theme tokens in narrow and wide dark layouts', async ({ page }, info) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  for (const width of [1440, 768, 390]) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/');
    await page.getByRole('button', { name: width < 720 ? '我的' : '设置', exact: true }).click();
    const group = page.getByRole('region', { name: '文章解析' });
    await expect(group.getByLabel('超时（秒）')).toHaveValue('10');
    await group.getByRole('switch', { name: '直连超时后使用代理' }).check();
    await group.scrollIntoViewIfNeeded();
    expect(await group.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await group.screenshot({ path: info.outputPath(`reading-network-dark-${width}.png`) });
  }
});

test('explicit proxy import and export choices fit all viewports', async ({ page }, info) => {
  for (const theme of ['light','dark'] as const) {
    await page.emulateMedia({ colorScheme: theme });
    for (const width of [1440,768,390]) {
      await page.setViewportSize({width,height:900});
      await page.goto('/');
      await page.getByRole('navigation',{name:width<720?'底部导航':'主要视图'}).getByRole('button',{name:'收件箱'}).click();
      const draft=page.getByLabel('收件箱输入：链接存文章，文本记随记');
      await draft.fill('https://fixture.invalid/article');
      const route=page.getByLabel('文章导入网络');
      await expect(route).toHaveValue('auto');
      await route.selectOption('proxy');
      await expect(route).toHaveValue('proxy');
      expect(await page.locator('.inbox-add__foot').evaluate(el=>el.scrollWidth-el.clientWidth)).toBeLessThanOrEqual(1);
      await page.locator('.inbox-add').screenshot({path:info.outputPath(`import-${theme}-${width}.png`)});
      const card=page.locator('.reading-card').first();
      await expect(card).toBeVisible();
      await card.click({button:'right'});
      const menu=page.getByRole('menu',{name:'另存文章'});
      await expect(menu.getByRole('menuitem',{name:'代理另存为 HTML',exact:true})).toBeVisible();
      await expect(menu.getByRole('menuitem',{name:'代理另存为 Markdown',exact:true})).toBeVisible();
      const bounds=await menu.boundingBox();
      expect(bounds!.x).toBeGreaterThanOrEqual(0);
      expect(bounds!.x+bounds!.width).toBeLessThanOrEqual(width);
      await menu.screenshot({path:info.outputPath(`export-${theme}-${width}.png`)});
    }
  }
});
