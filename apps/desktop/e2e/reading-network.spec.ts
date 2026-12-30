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
      await expect(timeout).toHaveValue('30');
      await expect(fallback).not.toBeChecked();
      await fallback.check();
      await timeout.fill('0');
      await save.click();
      await expect(group.getByRole('alert')).toContainText('1–120');
      await timeout.fill('30');
      await group.getByLabel('本机 HTTP 代理').fill('http://user:secret@127.0.0.1:7890');
      await save.click();
      await expect(group.getByRole('alert')).toContainText('不含账号密码');
      await group.getByLabel('本机 HTTP 代理').fill('http://127.0.0.1:7890');
      await timeout.fill('18');
      await save.click();
      await expect(group.getByRole('status')).toContainText('已保存');
    } else {
      await expect(timeout).toHaveValue('18');
      await expect(fallback).toBeChecked();
      await expect(group.getByLabel('本机 HTTP 代理')).toHaveValue('http://127.0.0.1:7890');
    }
    await group.scrollIntoViewIfNeeded();
    expect(await group.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await group.screenshot({ path: info.outputPath(`reading-network-${width}.png`) });
  }
  const settings = await page.evaluate(() => JSON.parse(localStorage.getItem('todo.reading-network-preview.v1') ?? '{}'));
  expect(settings).toEqual({ timeout_secs: 18, proxy_on_timeout: true, proxy_url: 'http://127.0.0.1:7890' });
});

test('reading network settings use theme tokens in narrow and wide dark layouts', async ({ page }, info) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  for (const width of [1440, 768, 390]) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/');
    await page.getByRole('button', { name: width < 720 ? '我的' : '设置', exact: true }).click();
    const group = page.getByRole('region', { name: '文章解析' });
    await expect(group.getByLabel('超时（秒）')).toHaveValue('30');
    await group.getByRole('switch', { name: '直连超时后使用代理' }).check();
    await group.scrollIntoViewIfNeeded();
    expect(await group.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await group.screenshot({ path: info.outputPath(`reading-network-dark-${width}.png`) });
  }
});
