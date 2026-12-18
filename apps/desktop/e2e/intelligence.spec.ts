import { expect, test } from '@playwright/test';

/**
 * The Intelligence view in the browser's mock bridge.
 *
 * It must show persisted audit history, findings, Standards and Roadmap as
 * read-only evidence. The mock has no filesystem, which is the point: the view
 * must never grow a write control that the real backend did not authorize.
 */

async function openIntelligence(page: import('@playwright/test').Page): Promise<void> {
  // Force the mock bridge: this spec covers the read-only view, not a live
  // `todo serve`. An existing preview server must not turn the fixtures off.
  await page.route('**/api/v1/health', (route) => route.abort());
  await page.goto('/');
  await page.getByRole('button', { name: /智能审计/ }).click();
  await expect(page.getByRole('heading', { name: '智能审计' })).toBeVisible();
}

test('shows audit history, findings, standards and roadmap without write controls', async ({ page }) => {
  await openIntelligence(page);

  const history = page.locator('.intelligence-history li');
  await expect(history).toHaveCount(2);
  await expect(history.first()).toContainText('run_mock_1');
  await expect(history.first().locator('.audit-dot--failed')).toHaveCount(1);

  await expect(page.locator('.intelligence-summary')).toContainText('运行2');
  await expect(page.locator('.intelligence-summary')).toContainText('活跃 Finding1');

  const detail = page.locator('.intelligence-detail');
  await expect(detail).toContainText('run_mock_1');
  await expect(detail).toContainText('pi.todo.duplicate_ids');

  const findings = page.locator('.intelligence-table tbody tr');
  await expect(findings).toHaveCount(1);
  await expect(findings.first()).toContainText('pi.todo.duplicate_ids');
  await expect(findings.first()).toContainText('dup001');
  await expect(findings.first()).toContainText('active');

  await expect(page.locator('.intelligence-code')).toContainText('make check-quick');
  await expect(page.locator('.roadmap-list')).toContainText('Project Intelligence');
  await expect(page.locator('.roadmap-list')).toContainText('Phase 1G');

  // Read-only by construction: no approve/write/apply surface exists.
  await expect(page.getByRole('button', { name: /批准|写入|应用|保存/ })).toHaveCount(0);
});

test('running an audit prepends a new run and selects it', async ({ page }) => {
  await openIntelligence(page);
  await expect(page.locator('.intelligence-history li')).toHaveCount(2);

  await page.getByRole('button', { name: '运行完整审计' }).click();

  await expect(page.locator('.intelligence-history li')).toHaveCount(3);
  await expect(page.locator('.intelligence-history li').first()).toContainText('run_mock_3');
  await expect(page.locator('.intelligence-detail')).toContainText('run_mock_3');
  await expect(page.getByRole('button', { name: '运行完整审计' })).toBeEnabled();
});

test('selecting an older run shows its own rule state and empty findings', async ({ page }) => {
  await openIntelligence(page);

  await page.locator('.intelligence-history button').nth(1).click();

  await expect(page.locator('.intelligence-detail')).toContainText('run_mock_0');
  await expect(page.locator('.intelligence-detail')).toContainText('partial');
  await expect(page.locator('.intelligence-table tbody tr')).toHaveCount(0);
  await expect(page.getByText('没有 Finding。')).toBeVisible();
});
