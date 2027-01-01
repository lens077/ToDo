import { InboxLibrary } from './InboxLibrary';
import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { ReadingModel } from '../hooks/useReading';
import {
  BATCH_SCOPE_LABEL,
  extractBatchUrls,
  normalizeInputUrl,
  countByState,
  hostOf,
  reading,
  type BatchScope,
  type ReadingNetworkRoute,
} from '../lib/reading';
import { Icon } from './Icon';
import { ReaderContextMenu } from './ReaderContextMenu';
import { MobileSavedActions } from './MobileSavedActions';
import { useArticleExport, openExportedFile, openExportedDir, DIR_MISSING_MESSAGE, type ExportNotice } from '../hooks/useArticleExport';
import { isAndroidRuntime } from '../lib/platform';
import { useAppSettings } from '../lib/appSettings';
import {
  markClipboardHandled,
  readClipboardLinks,
  type ClipboardCandidate,
} from '../lib/clipboardLinks';
import {
  cancelSync,
  formatSyncProgress,
  formatSyncReport,
  isTauriRuntime,
  linkLabel,
  onSyncEvents,
  type LinkStatus,
  type SyncProgress,
  type SyncReport,
} from '../lib/readingSync';
import { authBridge } from '../lib/auth';

export function ReadingView({model}:{model:ReadingModel}) {
  const online=model.online;
  const [draft, setDraft] = React.useState('');
  const [networkRoute, setNetworkRoute] = React.useState<ReadingNetworkRoute>('auto');
  const [proxyChecking,setProxyChecking] = React.useState(false);
  const [proxyError,setProxyError] = React.useState('');
  const saving = React.useRef(false);
  const linkBusy = model.adding || model.batch.running || proxyChecking;
  async function withSave(route: ReadingNetworkRoute, action: () => Promise<void>) {
    if (saving.current || linkBusy) return;
    saving.current = true;
    setProxyError('');
    setProxyChecking(true);
    try {
      if (route === 'proxy' || route === 'fallback') {
        const address = isTauriRuntime()
          ? (await invoke<{proxy_url:string}>('reading_network_settings')).proxy_url
          : (JSON.parse(localStorage.getItem('todo.reading-network-preview.v1') || '{}').proxy_url ?? 'http://127.0.0.1:7890');
        if (!address?.trim()) {
          setProxyError('尚未配置代理地址，请在设置 → 文章解析中填写。链接未丢失。');
          return;
        }
      }
      await action();
    } catch {
      setProxyError('保存未完成，请检查文章网络设置后重试。');
    } finally {
      saving.current = false;
      setProxyChecking(false);
    }
  }
  const inputRef = React.useRef<HTMLInputElement>(null);
  const [batchOpen, setBatchOpen] = React.useState(false);
  const [batchRoute,setBatchRoute] = React.useState<ReadingNetworkRoute>('fallback');
  const [batchScope, setBatchScope] = React.useState<BatchScope>('all');
  const [batchDraft, setBatchDraft] = React.useState('');
  const [clipboard, setClipboard] = React.useState<ClipboardCandidate | null>(null);
  const [settings] = useAppSettings();
  // 列表卡片右键另存为（sv2md9）：菜单记录文章与弹出位置，导出结果与阅读页同一套提示。
  const [exportMenu, setExportMenu] = React.useState<{ id: string; x: number; y: number } | null>(null);
  const [exportNotice, setExportNotice] = React.useState<ExportNotice | null>(null);
  const reportExportNotice = React.useCallback((notice:ExportNotice)=>setExportNotice(notice),[]);
  // 「复制路径」点了之后按钮短暂显示「已复制」，让用户知道剪贴板里是目录绝对路径。
  const [copiedPath, setCopiedPath] = React.useState(false);
  const copyExportPath = React.useCallback(async (dir: string) => {
    if (!dir) return;
    try {
      await navigator.clipboard.writeText(dir);
      setCopiedPath(true);
      window.setTimeout(() => setCopiedPath(false), 1200);
    } catch {
      // 剪贴板权限被拒时保持原样，不打断提示条。
    }
  }, []);
  const { exportArticle, exportBusy } = useArticleExport(reportExportNotice);
  // 带「打开」按钮的成功通知停留更久，其余 6 秒。
  React.useEffect(() => {
    if (!exportNotice) return undefined;
    const ttl = exportNotice.path ? 12000 : 6000;
    const timer = window.setTimeout(() => setExportNotice(null), ttl);
    return () => window.clearTimeout(timer);
  }, [exportNotice]);
  // 窄屏 composer 的 placeholder 换短文案（长文案在 320px 宽度下会被截断）。
  const [narrow] = React.useState(() => window.matchMedia('(max-width: 719px)').matches);
  // 「从浏览器保存」是桌面交互（连弹两个 prompt 拿 URL 与 outerHTML）；
  // Android/iOS WebView 上会弹原生 prompt（验收截图 2026-11-21），移动端隐藏。
  const isMobilePlatform = /android|iphone|ipad/i.test(navigator.userAgent);
  const counts = React.useMemo(() => countByState(model.articles.filter(article=>article.kind==='article' && !['pending','failed'].includes(article.parse_status))), [model.articles]);
  const kindCounts = React.useMemo(
    () => ({
      article: model.articles.filter((article) => article.kind === 'article').length,
      note: model.articles.filter((article) => article.kind === 'note').length,
    }),
    [model.articles],
  );
  const batchUrls = React.useMemo(() => extractBatchUrls(batchDraft, batchScope), [batchDraft, batchScope]);
  // A′ 识别：单一 http/https 前缀 → 文章；其余文本 → 随记。多条链接走批量
  // 管线（按钮文案随路由走，避免「贴两条链接却显示存入随记」的错位）。
  const detectedUrl = React.useMemo(() => normalizeInputUrl(draft), [draft]);
  const isLinkDraft =
    draft.trim() !== '' && (detectedUrl !== null || extractBatchUrls(draft, 'all').length > 1);

  // 每次进阅读视图看一眼剪贴板；同一段内容只在第一次提示（指纹写在 localStorage）。
  // 设置里关掉剪贴板读取后不再调用任何读取接口。
  React.useEffect(() => {
    if (!settings.clipboardImport) {
      setClipboard(null);
      return;
    }
    let cancelled = false;
    void readClipboardLinks().then((candidate) => {
      if (!cancelled) setClipboard(candidate);
    });
    return () => {
      cancelled = true;
    };
  }, [settings.clipboardImport]);

  const dismissClipboard = () => {
    if (clipboard) markClipboardHandled(clipboard.fingerprint);
    setClipboard(null);
  };

  const importClipboard = (route = networkRoute) => withSave(route, async () => {
    if (!clipboard) return;
    const urls = clipboard.urls;
    if (urls.length === 1 && !await model.add(urls[0], route)) return;
    if (urls.length > 1) {
      const failures = await model.addBatch(urls, route);
      if (failures.length) {
        setClipboard({...clipboard, urls:failures.map(f => f.url)});
        setProxyError(`未保存 ${failures.length} 条链接：${failures[0].message}`);
        return;
      }
    }
    markClipboardHandled(clipboard.fingerprint);
    setClipboard(null);
  });

  const submit = (route = networkRoute) => withSave(route, async () => {
    if (!draft.trim()) return;
    const pasted = extractBatchUrls(draft, 'all');
    if (pasted.length > 1) {
      const failures = await model.addBatch(pasted, route);
      setDraft(failures.map(f => f.url).join(' '));
      if (failures.length) setProxyError(`未保存 ${failures.length} 条链接：${failures[0].message}`);
      inputRef.current?.focus();
      return;
    }
    const saved = await model.add(detectedUrl || draft, route);
    if (saved) {
      setDraft('');
      inputRef.current?.focus();
    }
  });

  /** A′ 工具行「打开文件」：dialog 选本地文件 → 导入管线（html/md 文章、txt 随记）。 */
  const openLocalFile = async () => {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const path = await open({
      multiple: false,
      title: '导入到收件箱',
      filters: [{ name: '文本内容', extensions: ['html', 'htm', 'md', 'markdown', 'txt'] }],
    });
    if (!path || Array.isArray(path)) return;
    await model.importFile(path);
  };

  const importCurrentBrowserPage = async () => {
    const url = window.prompt('粘贴浏览器当前页面的 URL');
    if (!url) return;
    const html = window.prompt('粘贴浏览器复制的页面 HTML（开发者工具中复制 outerHTML）');
    if (!html) return;
    await model.importBrowserPage(url, html);
  };

  return (
    <section className="reading-view" aria-labelledby="reading-title">
      {/* A′ 定稿头部：单行制（标题 + 统计 + 同步状态芯片），说明降级为输入条 hint。 */}
      <header className="inbox-head" id="reading-title">
        <h1>收件箱</h1>
        <span className="inbox-stats">
          <span><b>{kindCounts.article}</b> 文章</span>

          <span className="inbox-stats__sep" aria-hidden="true">·</span>
          <span><b>{counts.unread}</b> 未读</span>
        </span>
        <span className="r6-net" role="status">{online?'已联网':'离线 · 本地可用'}</span>
        <SyncControl disabled={model.adding || model.batch.running} onSynced={model.refresh} inHeader />
      </header>

      <form
        className={`inbox-add${model.adding ? ' is-busy' : ''}${draft.trim() ? (isLinkDraft ? ' is-link' : ' is-note') : ''}`}
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <span className="inbox-add__icon" aria-hidden="true">
          <Icon name={isLinkDraft ? 'link' : 'capture'} />
        </span>
        <input
          ref={inputRef}
          type="text"
          autoComplete="off"
          spellCheck={false}
          name="inbox"
          placeholder="粘贴文章链接"
          aria-label="文章链接"
          value={draft}
          disabled={linkBusy}
          onChange={(event) => {
            setDraft(event.target.value);
            setProxyError('');
            if (model.addError) model.clearAddError();
          }}
        />
        <div className="inbox-link-actions">
          <button type="button" className="inbox-add__tool direct-proxy-action" disabled={linkBusy || !isLinkDraft} onClick={() => void submit('proxy')} title="只通过已配置的代理解析，不等待直连">代理保存</button>
          <button type="submit" className="solid-action" disabled={linkBusy || !draft.trim()}>
            {model.adding ? '保存中…' : '保存链接'}
          </button>
        </div>
        {proxyError && !batchOpen && <p className="reading-add__error inbox-add__alert" role="alert">{proxyError}</p>}
        <div className="inbox-add__foot">
          <span
            className={`inbox-hint${draft.trim() ? (isLinkDraft ? ' is-link' : ' is-note') : ''}`}

            role="status"
          >
            先保存到本机，联网后解析
          </span>
          {(isLinkDraft || batchOpen || clipboard) && (
            <label className="reading-route-choice">
              <span>文章网络</span>
              <select aria-label="文章导入网络" value={networkRoute} disabled={linkBusy}
                onChange={event => setNetworkRoute(event.target.value as ReadingNetworkRoute)}>
                <option value="auto">优先直连</option>
                <option value="proxy">直接代理</option>
              </select>
            </label>
          )}
          <span className="inbox-add__spacer" />
          {!isMobilePlatform && (
            <button type="button" className="inbox-add__tool" disabled={model.adding || model.batch.running} data-tip="从浏览器保存当前页——抓取浏览器当前标签页的正文，解析后存为文章（桌面端功能）。" onClick={() => void importCurrentBrowserPage()}>
              <Icon name="external" /> 浏览器保存
            </button>
          )}
          <button type="button" className="inbox-add__tool" disabled={model.adding || model.batch.running} data-tip="打开本地文件导入——支持 HTML / Markdown / 纯文本；在文件管理器里「打开方式」选 Virgo 同效，都落进收件箱。" onClick={() => void openLocalFile()}>
            <Icon name="folder" /> 打开文件
          </button>
          <button type="button" className="inbox-add__tool" disabled={model.adding || model.batch.running} data-tip="批量导入——粘贴多行链接一次存为多篇，自动忽略链接之外的文字，支持微信公众号与 X（推特）链接。" onClick={() => setBatchOpen(true)}>
            <Icon name="download" /> 批量导入
          </button>
        </div>
        {model.addError && (
          <p className="reading-add__error inbox-add__alert" role="alert">{model.addError}</p>
        )}
        {model.addNotice && (
          <p className="reading-add__status" role="status">{model.addNotice}</p>
        )}
      </form>

      {batchOpen && (
        <div className="reading-batch" aria-label="批量导入">
          <textarea
            value={batchDraft}
            onChange={(event) => setBatchDraft(event.target.value)}
            placeholder="粘贴包含链接的内容，例如聊天记录或笔记。链接之外的文字会被忽略。"
            aria-label="批量导入内容"
            rows={5}
            disabled={model.batch.running}
          />
          <label className="reading-batch__strategy">
            <span>导入策略</span>
            <select aria-label="批量导入策略" value={batchRoute} disabled={linkBusy}
              onChange={event=>{setBatchRoute(event.target.value as ReadingNetworkRoute);setProxyError('');}}>
              <option value="fallback">优先直连，连接失败或超时走代理</option>
              <option value="proxy">全部代理</option>
              <option value="direct">仅直连</option>
            </select>
          </label>
          {proxyError && <p className="reading-add__error" role="alert">{proxyError}</p>}
          <div className="reading-batch__row" role="group" aria-label="导入范围">
            {(Object.keys(BATCH_SCOPE_LABEL) as BatchScope[]).map((scope) => (
              <button
                type="button"
                key={scope}
                className={`due-summary__chip${batchScope === scope ? ' is-active' : ''}`}
                aria-pressed={batchScope === scope}
                disabled={model.batch.running}
                onClick={() => setBatchScope(scope)}
              >
                <span>{BATCH_SCOPE_LABEL[scope]}</span>
                <strong>{extractBatchUrls(batchDraft, scope).length}</strong>
              </button>
            ))}
            <span className="reading-batch__hint">全部类型同时支持普通网页文章</span>
            <span className="reading-batch__spacer" />
            <button
              type="button"
              disabled={batchUrls.length === 0 || linkBusy}
              onClick={() => void withSave(batchRoute,async()=>{
                const failures=await model.addBatch(batchUrls,batchRoute);
                setBatchDraft(failures.map(f=>f.url).join('\n'));
                if(!failures.length)setBatchOpen(false);
              })}
            >
              {model.batch.running ? '正在放入列表…' : '导入'}
            </button>
            <button type="button" className="reading-add__browser" onClick={() => setBatchOpen(false)}>
              关闭
            </button>
          </div>
          {model.batch.total > 0 && !model.batch.running && (
            <p className="reading-add__status" role="status">
              已放入 {model.batch.ok} 条，正文在后台解析；可直接继续添加。
              {model.batch.failed > 0 && ` 另有 ${model.batch.failed} 条链接无法识别。`}
            </p>
          )}
          {model.batchErrors.length > 0 && (
            <ul className="reading-batch__errors" role="list">
              {model.batchErrors.slice(-5).map((failure) => (
                <li key={failure.url} title={failure.url}>
                  <span>{failure.url}</span> — {failure.message}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {clipboard && (
        <div className="reading-clipboard" role="status" aria-label="剪贴板链接">
          <span className="reading-clipboard__icon" aria-hidden="true"><Icon name="link" /></span>
          <span className="reading-clipboard__copy">
            {clipboard.urls.length === 1 ? (
              <>
                剪贴板里有链接 <strong>{hostOf(clipboard.urls[0])}</strong>，要导入吗？
              </>
            ) : (
              <>剪贴板里有 {clipboard.urls.length} 条链接，要全部导入吗？</>
            )}
          </span>
          <span className="reading-clipboard__actions">
            <button type="button" className="text-action direct-proxy-action" disabled={linkBusy} onClick={() => void importClipboard('proxy')}>代理导入</button>
            <button type="button" className="text-action text-action--primary" disabled={linkBusy} onClick={() => void importClipboard()}>
              {clipboard.urls.length === 1 ? '导入' : '批量导入'}
            </button>
            <button type="button" className="text-action" disabled={linkBusy} onClick={dismissClipboard}>
              忽略
            </button>
          </span>
        </div>
      )}

      {model.error && <p className="reading-notice" role="alert">{model.error}</p>}

      {exportNotice && (
        <p
          className={`reading-notice${exportNotice.kind === 'error' ? '' : ' reading-notice--ok'}${exportNotice.path || exportNotice.redownload ? ' reading-notice--actions' : ''}`}
          role={exportNotice.kind === 'error' || exportNotice.kind === 'dir-missing' ? 'alert' : 'status'}
          data-testid="reading-export-notice"
        >
          <span className="reading-notice__message">{exportNotice.message}</span>
          {exportNotice.kind === 'dir-missing' && exportNotice.redownload ? (
            <button
              type="button"
              disabled={exportBusy}
              onClick={() => {
                const target = exportNotice.redownload;
                if (target) void exportArticle(target.id, target.format, target.route);
              }}
            >
              <Icon name="download" /> 重新下载
            </button>
          ) : (
            <>
              {exportNotice.path && (
                <button type="button" onClick={() => void openExportedFile(exportNotice, reportExportNotice)}>
                  <Icon name="external" /> 打开
                </button>
              )}
              {!exportNotice.mobile && exportNotice.dir && (
                <button type="button" onClick={() => void openExportedDir(exportNotice, reportExportNotice)}>
                  <Icon name="folder" /> 打开目录
                </button>
              )}
              {exportNotice.mobile && exportNotice.path && exportNotice.redownload && (
                <MobileSavedActions
                  record={{ articleId: exportNotice.redownload.id, path: exportNotice.path, uri: exportNotice.uri, receiptId: exportNotice.receiptId, format: exportNotice.redownload.format }}
                  onResave={() => { if (exportNotice.redownload) void exportArticle(exportNotice.redownload.id, 'html'); }}
                />
              )}
              {!exportNotice.mobile && exportNotice.dir && (
                <button type="button" onClick={() => void copyExportPath(exportNotice.dir ?? '')}>
                  {copiedPath ? <Icon name="check" /> : <Icon name="copy" />} {copiedPath ? '已复制' : '复制路径'}
                </button>
              )}
            </>
          )}
        </p>
      )}

      <InboxLibrary model={model} onExport={(id,position)=>{if(!exportBusy)setExportMenu({id,...position});}} />
      {exportMenu && (
        <ReaderContextMenu
          x={exportMenu.x}
          y={exportMenu.y}
          onExport={(format, route) => void exportArticle(exportMenu.id, format, route)}
          onClose={() => setExportMenu(null)}
        />
      )}
    </section>
  );
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(command, args);
}

/// 与 todo-sync 服务器（todo-sync.apikv.com）对账。同步绑定账号（2026-11-28
/// 拍板）：登录后授权服务随激活/刷新响应下发同步凭据，App 启动即交给 Rust
/// 常驻线程——它保持 `/stream` 长连接，连上先补推离线期间攒下的条目，之后
/// 每次服务器变更自动对账；断线退避重试。手工 token 配置已删除；未登录或
/// 服务端未配置时这里只展示状态与「立即对账」（凭据可用的前提下）。
/// 头部用状态芯片形态（inHeader）：teal 圆点 + 状态文案。
function SyncControl({ disabled, onSynced, inHeader = false }: { disabled: boolean; onSynced: () => void; inHeader?: boolean }) {
  const [open, setOpen] = React.useState(false);
  const [busy, setBusy] = React.useState(false);
  const [progress, setProgress] = React.useState<SyncProgress | null>(null);
  const [report, setReport] = React.useState<string | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const [link, setLink] = React.useState<LinkStatus>({ state: 'idle', retry_in: 0, error: null });
  const [signedIn, setSignedIn] = React.useState<boolean | null>(null);
  const onSyncedRef = React.useRef(onSynced);
  onSyncedRef.current = onSynced;

  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    let stop: (() => void) | undefined;
    void authBridge.status().then((status) => setSignedIn(status.signed_in)).catch(() => setSignedIn(null));
    const unlistenAuth = authBridge.subscribe((status) => setSignedIn(status.signed_in));
    void onSyncEvents({
      onLink: (status) => {
        setLink(status);
        if (status.state === 'offline' && status.error) setError(status.error);
        if (status.state === 'online') setError(null);
      },
      onStart: () => {
        setBusy(true);
        setProgress(null);
      },
      onProgress: (next) => setProgress(next),
      onSynced: (next) => {
        setBusy(false);
        setProgress(null);
        setError(null);
        setReport(formatSyncReport(next));
        // 只有真的拉到了新条目才刷新列表，避免每次心跳都重排卡片。
        if (next.pulled > 0) onSyncedRef.current();
      },
      onError: (message) => {
        setBusy(false);
        setProgress(null);
        setError(message);
      },
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => {
      stop?.();
      void unlistenAuth.then((off) => off());
    };
  }, []);

  if (!isTauriRuntime()) return null;

  const run = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    // 决策⑩：凭据就是账号令牌；未登录时没有对账可言。
    const config = await authBridge.syncCredentials().catch(() => null);
    if (!config) {
      setBusy(false);
      setError('未登录：登录后自动同步文章列表');
      return;
    }
    try {
      const result = await call<SyncReport>('reading_sync_now', { base: config.base, token: config.token });
      setReport(formatSyncReport(result));
      onSynced();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };

  const headerChip = () => {
    if (busy) return { text: '同步中…', state: 'busy' as const };
    switch (link.state) {
      case 'online':
        return { text: '已同步', state: 'online' as const };
      case 'connecting':
        return { text: '连接中…', state: 'busy' as const };
      case 'offline':
        return { text: '离线', state: 'offline' as const };
      default:
        return { text: '同步', state: 'idle' as const };
    }
  };
  const chip = inHeader ? headerChip() : null;

  return (
    <span className="reading-sync">
      <button
        type="button"
        className={inHeader ? 'inbox-sync' : 'reading-add__browser'}
        disabled={disabled || busy}
        title={link.state === 'idle' ? '与 todo-sync 服务器双向对账（绑定账号，登录即自动同步）' : linkLabel(link)}
        onClick={() => setOpen((current) => !current)}
      >
        {chip && <i className="inbox-sync__dot" data-state={chip.state} aria-hidden="true" />}
        {chip ? chip.text : busy ? '同步中…' : '同步'}
      </button>
      {open && (
        <span className="reading-sync__panel">
          <span className="reading-sync__hint">
            {signedIn === false
              ? '未登录：登录后自动同步文章列表（绑定账号，无需配置 token）'
              : '同步已绑定账号：登录后自动对账，令牌随账号刷新自动续期'}
          </span>
          <span className="reading-sync__actions">
            <button type="button" className="reading-sync__run" disabled={busy} onClick={() => void run()}>
              立即对账
            </button>
            {busy && (
              <button type="button" className="text-action reading-sync__cancel" onClick={() => void cancelSync()}>
                取消
              </button>
            )}
          </span>
          <span className="reading-sync__state" data-state={link.state}>
            {linkLabel(link)}
          </span>
          {busy && progress && (
            <span className="reading-sync__report" role="status">{formatSyncProgress(progress)}</span>
          )}
          {report && <span className="reading-sync__report" role="status">{report}</span>}
          {error && <span className="reading-sync__error" role="alert">{error}</span>}
        </span>
      )}
    </span>
  );
}
