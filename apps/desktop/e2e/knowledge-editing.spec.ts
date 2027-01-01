import { expect, test, type Page } from '@playwright/test';

/**
 * Knowledge editing against the mock contract (`lib/knowledge.ts`).
 *
 * The HTML textarea normalizes CRLF to LF; the mock restores the file's line
 * endings and BOM exactly like the Rust writer. These tests cover the
 * interaction contract: no-op saves, conflict banner, leave protection, and
 * restore. Byte-level fidelity is asserted by `crates/todo-core/tests/knowledge_edit.rs`.
 */
const nav = (page: Page) => page.getByRole('navigation', { name: '主要视图' }).getByRole('button', { name: '工作空间' });

async function openDetail(page: Page, projectIndex = 0) {
  await page.goto('/');
  await nav(page).click();
  const cards = page.locator('.ws-project');
  await page.getByRole('button', { name: '添加项目' }).click();
  if ((await cards.count()) <= projectIndex) {
    await page.getByRole('button', { name: '添加项目' }).click();
  }
  await cards.nth(projectIndex).getByRole('button', { name: /档案/ }).click();
  await expect(page.getByTestId('project-detail')).toBeVisible();
}

async function openReadme(page: Page): Promise<void> {
  await page.getByRole('button', { name: '扫描文档' }).click();
  await expect(page.getByText(/文档扫描完成：3 个文件/)).toBeVisible();
  await page
    .getByTestId('knowledge-docs')
    .locator('.ws-doc', { hasText: 'README.md' })
    .locator('.ws-doc__open')
    .click();
  await expect(page.getByTestId('knowledge-reader')).toBeVisible();
}

async function enterEditing(page: Page) {
  await page.getByRole('button', { name: '编辑' }).click();
  const editor = page.getByTestId('knowledge-editor');
  await expect(editor).toBeVisible();
  return editor;
}

test.describe('知识文档编辑', () => {
  test('edit → save → no-op save is disabled; content survives leaving the editor', async ({ page }) => {
    await openDetail(page);
    await openReadme(page);

    const editor = await enterEditing(page);
    await expect(page.getByRole('button', { name: '保存', exact: true })).toBeDisabled();
    await editor.fill('# 演示项目\n\n新的目标 argonaut\n');
    await expect(page.getByRole('button', { name: '保存', exact: true })).toBeEnabled();

    await page.getByRole('button', { name: '保存', exact: true }).click();
    await expect(page.getByText('已保存', { exact: true })).toBeVisible();
    // A save that changed nothing is a no-op: the button disables again.
    await expect(page.getByRole('button', { name: '保存', exact: true })).toBeDisabled();

    await page.getByRole('button', { name: '取消', exact: true }).click();
    const reader = page.getByTestId('knowledge-reader');
    await expect(reader).toContainText('新的目标 argonaut');
  });

  test('unsaved changes block document and project switches until confirmed', async ({ page }) => {
    await openDetail(page);
    await openReadme(page);
    const editor = await enterEditing(page);
    await editor.fill('# 演示项目\n\n未保存的修改\n');
    // A second project exists so the project-switch guard has a target.
    await page.getByRole('button', { name: '添加项目' }).click();
    await expect(page.locator('.ws-project')).toHaveCount(2);

    // Switching documents asks first; dismissing keeps the buffer.
    await page.locator('.ws-doc', { hasText: 'notes.md' }).locator('.ws-doc__open').click();
    await expect(page.locator('.action-dialog')).toContainText('未保存的修改');
    await page.locator('.action-dialog').getByRole('button', { name: '取消', exact: true }).click();
    await expect(editor).toHaveValue('# 演示项目\n\n未保存的修改\n');

    // Switching projects asks too.
    await page.locator('.ws-project').nth(1).getByRole('button', { name: /档案/ }).click();
    await expect(page.locator('.action-dialog')).toContainText('未保存的修改');
    await page.locator('.action-dialog').getByRole('button', { name: '取消', exact: true }).click();
    await expect(editor).toBeVisible();

    // Accepting discards the buffer and opens the requested document.
    await page.locator('.ws-doc', { hasText: 'notes.md' }).locator('.ws-doc__open').click();
    await page.locator('.action-dialog').getByRole('button', { name: '丢弃修改', exact: true }).click();
    await expect(page.getByTestId('knowledge-editor')).toHaveCount(0);
    await expect(page.getByTestId('knowledge-reader')).toContainText('随手记');
  });

  test('conflict banner offers reload and copy instead of force-overwrite', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await openDetail(page);
    await openReadme(page);
    const editor = await enterEditing(page);
    const mine = '# 演示项目\n\n我在 Virgo 里改的内容\n';
    await editor.fill(mine);

    // Simulate an external editor (an agent, another tool) writing the file.
    const overwritten = await page.evaluate(() => {
      const hooks = (window as unknown as {
        __virgoKnowledgeTest?: { overwrite(documentId: string, markdown: string): boolean };
      }).__virgoKnowledgeTest;
      return hooks?.overwrite('kdoc-README.md', '# 演示项目\n\n外部改过的内容\n');
    });
    expect(overwritten).toBe(true);

    await page.getByRole('button', { name: '保存', exact: true }).click();
    const banner = page.getByTestId('knowledge-conflict');
    await expect(banner).toBeVisible();
    await expect(banner).toContainText('文件已在外部修改，保存被拒绝。');
    await expect(page.getByRole('button', { name: '强制覆盖' })).toHaveCount(0);
    // The dirty buffer is never lost by a failed save.
    await expect(editor).toHaveValue(mine);

    await page.getByRole('button', { name: '复制我的修改' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(mine);

    await page.getByRole('button', { name: '重新加载' }).click();
    await expect(page.getByTestId('knowledge-editor')).toHaveCount(0);
    await expect(page.getByTestId('knowledge-reader')).toContainText('外部改过的内容');
  });

  test('history lists restore points and restore is byte-exact', async ({ page }) => {
    await openDetail(page);
    await openReadme(page);
    const editor = await enterEditing(page);
    await editor.fill('# 演示项目\n\n改过的目标\n');
    await page.getByRole('button', { name: '保存', exact: true }).click();
    await expect(page.getByText('已保存', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: '取消', exact: true }).click();

    await page.getByTestId('knowledge-reader').getByRole('button', { name: '历史' }).click();
    const history = page.getByTestId('knowledge-history');
    await expect(history).toBeVisible();
    await expect(history.locator('.ws-history__entry')).toHaveCount(1);
    await expect(history).toContainText('保存前');

    // Selecting a version shows the left/right line diff.
    await history.locator('.ws-history__pick').click();
    const diff = page.getByTestId('knowledge-diff');
    await expect(diff).toBeVisible();
    await expect(diff.locator('.ws-diff__row--removed')).toContainText('改过的目标');
    await expect(
      diff.locator('.ws-diff__row--added', { hasText: '目标与范围' }),
    ).toHaveCount(1);

    await history.getByRole('button', { name: '恢复' }).click();
    await page.locator('.action-dialog').getByRole('button', { name: '恢复版本', exact: true }).click();
    await expect(page.getByTestId('knowledge-reader')).toContainText('目标与范围');
    await expect(page.getByTestId('knowledge-reader')).not.toContainText('改过的目标');
  });

  test('frontmatter form replaces only the value and conflicts on stale base', async ({ page }) => {
    await openDetail(page);
    await openReadme(page);

    const section = page.getByTestId('knowledge-frontmatter');
    await expect(section).toBeVisible();
    await expect(section.getByLabel('元数据 name')).toHaveValue('demo');
    await expect(section.getByLabel('元数据 tags')).toBeDisabled();
    await expect(section).toContainText('sequence 值请用源码编辑');

    // Metadata edits participate in leave protection just like the source editor.
    await section.getByLabel('元数据 description').fill('新的说明');
    await page.locator('.ws-doc', { hasText: 'notes.md' }).locator('.ws-doc__open').click();
    await expect(page.locator('.action-dialog')).toContainText('未保存的修改');
    await page.locator('.action-dialog').getByRole('button', { name: '取消', exact: true }).click();
    await expect(section.getByLabel('元数据 description')).toHaveValue('新的说明');

    await section.getByRole('button', { name: '保存元数据' }).click();
    await expect(section.getByRole('status')).toHaveText('元数据已保存');
    await expect(section.getByLabel('元数据 description')).toHaveValue('新的说明');

    // The source buffer keeps the whole block; only the value changed.
    await page.getByTestId('knowledge-reader').getByRole('button', { name: '编辑' }).click();
    await expect(page.getByTestId('knowledge-editor')).toHaveValue(
      '---\nname: demo\ndescription: 新的说明\ntags: [demo, e2e]\n---\n# 演示项目\n\n目标与范围。\n',
    );
    await page.getByRole('button', { name: '取消', exact: true }).click();

    // An external edit after read turns the metadata save into a conflict.
    await page.evaluate(() => {
      const hooks = (window as unknown as {
        __virgoKnowledgeTest?: { overwrite(documentId: string, markdown: string): boolean };
      }).__virgoKnowledgeTest;
      return hooks?.overwrite(
        'kdoc-README.md',
        '---\nname: demo\ndescription: 外部改过\ntags: [demo, e2e]\n---\n# 演示项目\n\n目标与范围。\n',
      );
    });
    await section.getByLabel('元数据 description').fill('冲突值');
    await section.getByRole('button', { name: '保存元数据' }).click();
    const banner = page.getByTestId('knowledge-conflict');
    await expect(banner).toBeVisible();
    await expect(section.getByLabel('元数据 description')).toHaveValue('冲突值');

    await page.getByRole('button', { name: '重新加载' }).click();
    await expect(page.getByTestId('knowledge-frontmatter').getByLabel('元数据 description')).toHaveValue(
      '外部改过',
    );
  });

  test('documents without frontmatter show no metadata form', async ({ page }) => {
    await openDetail(page);
    await page.getByRole('button', { name: '扫描文档' }).click();
    await expect(page.getByText(/文档扫描完成：3 个文件/)).toBeVisible();
    await page
      .getByTestId('knowledge-docs')
      .locator('.ws-doc', { hasText: 'notes.md' })
      .locator('.ws-doc__open')
      .click();
    await expect(page.getByTestId('knowledge-reader')).toBeVisible();
    await expect(page.getByTestId('knowledge-frontmatter')).toHaveCount(0);
  });

  test('preview, keyboard save, and aria-live status', async ({ page }) => {
    await openDetail(page);
    await openReadme(page);
    const editor = await enterEditing(page);
    await editor.fill('# 演示项目\n\n**加粗预览**\n');

    await page.getByRole('button', { name: '预览' }).click();
    const preview = page.getByTestId('knowledge-preview');
    await expect(preview.locator('strong')).toHaveText('加粗预览');
    await page.getByRole('button', { name: '返回编辑' }).click();
    await expect(editor).toHaveValue('# 演示项目\n\n**加粗预览**\n');

    await editor.press(process.platform === 'darwin' ? 'Meta+s' : 'Control+s');
    const status = page.locator('.ws-reader__status[aria-live="polite"]');
    await expect(status).toHaveText('已保存');
  });
});