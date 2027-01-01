import { test, expect } from '@playwright/test';
import { mkdirSync } from 'node:fs';
const evidence = process.env.VIRGO_R06_EVIDENCE;
for (const width of [320, 390, 768, 1440])
  test('R06 inbox ' + width, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/');
    await expect(
      page.getByRole('navigation', { name: '主要视图' }),
    ).toHaveCount(1);
    await expect(
      page.getByRole('button', { name: '随记', exact: true }),
    ).toBeVisible();
    await expect(page.getByTestId('r6-library')).toBeVisible();
    const card = page.getByTestId('reading-card').first();
    await expect(card).toBeVisible();
    await expect(
      card.getByRole('button', { name: '打开', exact: true }),
    ).toBeVisible();
    await expect(
      card.getByRole('button', { name: '复制路径', exact: true }),
    ).toBeDisabled();
    await card.getByRole('button', { name: '添加文章到目录' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: '目录名称' }).fill('技术资料');
    await dialog.getByRole('button', { name: '创建', exact: true }).click();
    await expect(dialog.getByRole('checkbox')).toBeChecked();
    await dialog.getByRole('button', { name: '完成' }).click();
    const library = page.getByTestId('r6-library');
    const tag = card.getByRole('button', { name: '技术资料', exact: true });
    if (width >= 390) {
      const hit = await tag.boundingBox(),
        chip = await tag.locator('span').boundingBox();
      expect(hit!.height).toBeGreaterThanOrEqual(44);
      expect(chip!.height).toBe(20);
      expect(
        await tag
          .locator('span')
          .evaluate((el) => getComputedStyle(el).fontSize),
      ).toBe('12px');
      await tag.focus();
      await page.keyboard.press('Enter');
      await expect(page.getByTestId('reading-card')).toHaveCount(1);
      await tag.evaluate((el) => el.blur());
    }
    if (evidence) {
      mkdirSync(evidence, { recursive: true });
      await card.screenshot({ path: evidence + '/tag-' + width + '.png' });
    }
    await library
      .getByLabel('分类目录')
      .getByRole('button', { name: /技术资料/ })
      .click();
    await expect(page.getByTestId('reading-card')).toHaveCount(1);
    await card.getByRole('button', { name: /^删除：/ }).click();
    await expect(page.getByRole('dialog')).toContainText(
      '已导出的文件不受影响',
    );
    await page.getByRole('button', { name: '取消', exact: true }).click();
    await expect(card).toBeVisible();
    const read = card.getByRole('button', { name: /^阅读：/ });
    const title = (await read.getAttribute('aria-label'))!.slice(3);
    await read.click();
    await expect(
      page.getByRole('heading', { name: title, exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('button', { name: '复制全文' })).toBeVisible();
    await page.getByRole('button', { name: '添加到目录', exact: true }).click();
    await expect(page.getByRole('dialog').getByRole('checkbox')).toBeChecked();
    await page.getByRole('button', { name: '完成', exact: true }).click();
    await page.getByRole('button', { name: '返回列表', exact: true }).click();
    const searchBtn = page.getByRole('button', {
      name: '搜索文章',
      exact: true,
    });
    if (await searchBtn.count()) await searchBtn.click();
    const search = page.getByRole('searchbox', { name: '搜索文章' });
    await expect(search).toBeVisible();
    const before = await search.boundingBox();
    await search.focus();
    await page.waitForTimeout(300);
    const after = await search.boundingBox();
    if (width >= 1000) {
      expect(after!.width).toBeGreaterThan(before!.width + 20);
      expect(
        Math.abs(after!.x + after!.width - before!.x - before!.width),
      ).toBeLessThan(4);
    }
    await search.fill('不存在的测试标题');
    await expect(page.getByTestId('reading-card')).toHaveCount(0);
    await search.fill('');
    await search.press('Escape');
    await expect(
      page.getByRole('button', { name: '日期', exact: true }),
    ).toBeVisible();
    await page.getByRole('button', { name: '日期', exact: true }).click();
    await page.getByLabel('按日期分组').uncheck();
    await page.keyboard.press('Escape');
    await page.getByRole('combobox', { name: '排序' }).selectOption('title');
    await page.getByRole('button', { name: '切换紧凑程度' }).click();
    await page.getByRole('button', { name: '切换列表与网格' }).click();
    await expect(page.locator('.r6-results.grid').first()).toBeVisible();
    const horizontal = await page.evaluate(
      () => document.documentElement.scrollWidth > window.innerWidth,
    );
    expect(horizontal).toBeFalsy();
    await page.getByRole('button', { name: '设置', exact: true }).click();
    await page
      .getByRole('combobox', { name: '目录最多行数' })
      .selectOption('2');
    await page.getByRole('button', { name: '关闭设置' }).click();
    await page.reload();
    await expect(
      page.getByRole('button', { name: /技术资料/ }).first(),
    ).toBeVisible();
    if (evidence) {
      mkdirSync(evidence, { recursive: true });
      await page
        .locator('.r6-logo')
        .evaluate((el) =>
          Promise.all(el.getAnimations().map((a) => a.finished)),
        );
      await page.screenshot({ path: evidence + '/inbox-' + width + '.png' });
      await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
      await page.screenshot({
        path: evidence + '/inbox-dark-' + width + '.png',
      });
    }
    await page.getByRole('button', { name: '随记', exact: true }).click();
    await expect(page.locator('.r6-nav [aria-current="page"]')).toHaveText(
      '随记',
    );
  });
for (const width of [390, 1440])
  test('内嵌手写按当前位置新增或原位编辑 ' + width, async ({ page }) => {
    await page.setViewportSize({ width, height: 850 });
    await page.goto('/');
    await page.getByRole('button', { name: '随记', exact: true }).click();
    await page.getByRole('button', { name: '新建随记' }).click();
    await page
      .locator('#inline-capture-text')
      .fill('段落甲\n\n段落乙\n\n段落丙');
    await page.getByRole('button', { name: '存入随记', exact: true }).click();
    await expect(
      page.locator('page-editor [contenteditable=true]').first(),
    ).toBeVisible();
    const shape = async () =>
      (await page.locator('page-editor').evaluate((e: any) =>
        e.doc
          .getBlocksByFlavour('affine:note')[0]
          .model.children.map((m: any) => ({
            id: m.id,
            type: m.flavour,
            text: m.text?.toString() || '',
            asset: m.sourceId || '',
          })),
      )) as { id: string; type: string; text: string; asset: string }[];
    const board = page.getByLabel('随记手写页'),
      tool = page
        .getByRole('group', { name: '记录模式' })
        .getByRole('button', { name: '手写', exact: true });
    const draw = async (y: number) => {
      await expect(board).toBeVisible();
      const r = await board.boundingBox();
      await page.mouse.move(r!.x + r!.width * 0.24, r!.y + r!.height * y);
      await page.mouse.down();
      await page.mouse.move(
        r!.x + r!.width * 0.72,
        r!.y + r!.height * (y + 0.11),
        { steps: 12 },
      );
      await page.mouse.up();
    };
    const middle = page
      .locator('affine-paragraph')
      .filter({ hasText: '段落乙' })
      .first();
    await middle.click();
    await tool.click();
    await draw(0.06);
    const yCoordinates=await page.locator('edgeless-editor').evaluate((el:any)=>el.doc.getBlocksByFlavour('affine:surface')[0].model.elementModels[0].points.map((p:number[])=>p[1]));
    expect(Math.max(...yCoordinates)-Math.min(...yCoordinates)).toBeGreaterThan(5);
    await page.getByRole('button', { name: '返回编辑', exact: true }).click();
    const image = page.locator('affine-image[data-virgo-ink-block=true]');
    await expect(image).toHaveCount(1);
    let data = await shape();
    const n = data.findIndex((b) => b.type === 'affine:image');
    expect(data[n - 1].text).toBe('段落乙');
    expect(data[n + 1].text).toBe('段落丙');
    const original = data[n];
    const pickInk = async () => {
      await image
        .locator('.affine-image-container')
        .click({ position: { x: 8, y: 8 } });
      await tool.click();
      await expect(board).toBeVisible();
    };
    await pickInk();
    await draw(0.55);
    if (
      !(await page
        .getByRole('button', { name: '撤销', exact: true })
        .isVisible())
    )
      await page.getByRole('button', { name: '手写工具选项' }).click();
    await page.getByRole('button', { name: '撤销', exact: true }).click();
    await page.getByRole('button', { name: '重做', exact: true }).click();
    await page.getByRole('button', { name: '取消本次手写' }).click();
    await expect(image).toHaveCount(1);
    data = await shape();
    expect(data[n]).toEqual(original);
    await pickInk();
    await draw(0.58);
    await page.getByRole('button', { name: '返回编辑', exact: true }).click();
    await expect(image).toHaveCount(1);
    data = await shape();
    expect(data[n].id).toBe(original.id);
    expect(data[n].asset).not.toBe(original.asset);
    const edited = data[n];
    if (evidence) {
      mkdirSync(evidence, { recursive: true });
      await page.screenshot({
        path: evidence + '/handwriting-' + width + '.png',
      });
    }
    await page
      .getByRole('navigation', { name: '主要视图' })
      .getByRole('button', { name: '收件箱' })
      .click();
    await page
      .getByRole('navigation', { name: '主要视图' })
      .getByRole('button', { name: '随记' })
      .click();
    const note = page
      .locator('.capture-summary')
      .filter({ hasText: '段落甲' })
      .first();
    await note.getByRole('button').first().click();
    await expect(image).toHaveCount(1);
    expect((await shape())[n]).toEqual(edited);
  });
test('空段手写：新块下方可接文字，取消新块不改邻段', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await page.goto('/');
  await page.getByRole('button', { name: '随记', exact: true }).click();
  await page.getByRole('button', { name: '新建随记' }).click();
  await page.locator('#inline-capture-text').fill('正文前段');
  await page.getByRole('button', { name: '存入随记', exact: true }).click();
  const para = page.locator('affine-paragraph').first();
  await para.click();
  const tool = page
    .getByRole('group', { name: '记录模式' })
    .getByRole('button', { name: '手写', exact: true });
  await tool.click();
  await expect(page.getByLabel('随记手写页')).toBeVisible();
  await page.getByRole('button', { name: '返回编辑', exact: true }).click();
  await expect(page.locator('affine-image')).toHaveCount(1);
  const count = await page.locator('affine-paragraph').count();
  expect(count).toBeGreaterThan(1);
  await page.locator('affine-paragraph').last().click();
  await tool.click();
  await expect(page.getByLabel('随记手写页')).toBeVisible();
  await page.getByRole('button', { name: '取消本次手写' }).click();
  await expect(page.locator('affine-image')).toHaveCount(1);
  await expect(page.locator('affine-paragraph')).toHaveCount(count);
  await page.locator('affine-paragraph').last().click();
  await tool.click();
  await expect(page.getByLabel('随记手写页')).toBeVisible();
  await page.getByRole('button', { name: '返回编辑', exact: true }).click();
  await expect(page.locator('affine-image')).toHaveCount(2);
  await expect
    .poll(() =>
      page
        .locator('page-editor')
        .evaluate(
          (e: any) =>
            e.std.selection.find('text')?.from.blockId ===
            e.doc.getBlocksByFlavour('affine:note')[0].model.children.at(-1)
              ?.id,
        ),
    )
    .toBe(true);
  await page.keyboard.insertText('手写之后的文字');
  await expect(page.locator('affine-paragraph').last()).toContainText(
    '手写之后的文字',
  );
});
test('320px 多目录完整收纳、真实点击与删除确认', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await page.addInitScript(() =>
    localStorage.setItem(
      'virgo.reading.collections.v1',
      JSON.stringify(
        Array.from({ length: 18 }, (_, i) => ({
          id: 'c' + i,
          label: '工程实践长目录 ' + i,
          articles: [],
        })),
      ),
    ),
  );
  await page.goto('/');
  const rail = page.getByLabel('分类目录');
  const more = rail.getByRole('button', { name: /其余.*个目录/ });
  await expect(more).toBeVisible();
  await more.click();
  await rail.getByRole('button', { name: /工程实践长目录 17/ }).click();
  await expect(page.getByTestId('reading-card')).toHaveCount(0);
  await rail.getByRole('button', { name: '全部', exact: true }).click();
  const count = await page.getByTestId('reading-card').count();
  const first = page.getByTestId('reading-card').first();
  const before = await first.getAttribute('data-article');
  await first.getByRole('button', { name: /删除：/ }).click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: '删除', exact: true })
    .click();
  await expect(page.getByTestId('reading-card')).toHaveCount(count - 1);
  await expect(page.locator('[data-article="' + before + '"]')).toHaveCount(0);
});
test('打开原文、复制全文与真实导出记录的路径契约', async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', {
      value: {
        writeText: async (value: string) => ((window as any).__copied = value),
      },
      configurable: true,
    });
    window.open = ((u: string) => ((window as any).__opened = u)) as any;
  });
  await page.goto('/');
  const card = page.getByTestId('reading-card').first();
  await card.getByRole('button', { name: '打开', exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).__opened))
    .toMatch(/^https?:\/\//);
  const id = await card.getAttribute('data-article');
  await card.getByRole('button', { name: /阅读：/ }).click();
  await page.getByRole('button', { name: '复制全文', exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).__copied))
    .toContain('知识');
  await page.getByRole('button', { name: '返回列表', exact: true }).click();
  await page.evaluate(
    (id) =>
      localStorage.setItem(
        'virgo.reading.exports',
        JSON.stringify({
          [id!]: {
            articleId: id,
            path: '/exports/test/article.html',
            dir: '/exports/test',
            format: 'html',
            images: 0,
            savedAt: 1,
          },
        }),
      ),
    id,
  );
  await page.reload();
  await page
    .locator('[data-article="' + id + '"]')
    .getByRole('button', { name: '复制路径', exact: true })
    .click();
  await expect
    .poll(() => page.evaluate(() => (window as any).__copied))
    .toBe('/exports/test/article.html');
});

test('平板统计只计算可读文章，不把随记算作未读',async({page})=>{
  await page.setViewportSize({width:768,height:1024});
  await page.goto('/');
  const stats=page.locator('.inbox-stats');
  const before=(await stats.textContent())!;
  await page.getByRole('button',{name:'随记',exact:true}).click();
  await page.getByRole('button',{name:'新建随记'}).click();
  await page.locator('#inline-capture-text').fill('用于验收未读计数的合成随记');
  await page.getByRole('button',{name:'存入随记',exact:true}).click();
  await page.getByRole('navigation',{name:'主要视图'}).getByRole('button',{name:'收件箱'}).click();
  await expect(stats).toHaveText(before);
});
