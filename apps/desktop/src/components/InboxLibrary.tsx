import { InboxShelfRail } from './InboxShelfRail';
import { confirmAction } from './ActionDialog';
import * as React from 'react';
import type { ReadingModel } from '../hooks/useReading';
import { MobileSavedActions } from './MobileSavedActions';
import { isAndroidRuntime } from '../lib/platform';
import {
  clearExportRecord,
  getExportRecord,
} from '../lib/readingExportRecords';
import {
  localDay,
  preferences,
  savePreferences,
  shelves,
  refreshShelves,
  articleRemovedFromShelves,
  visibleArticles,
} from '../lib/inboxLibrary';
import { coverSource, readingState, hostOf, type ReadingArticle } from '../lib/reading';
import {
  ArticleQuickActions,
  ShelfPicker,
  FolderPlus,
} from './InboxArticleActions';
import { Icon } from './Icon';
import './InboxLibrary.css';

const states = [
  ['all', '全部'],
  ['unread', '未读'],
  ['reading', '阅读中'],
  ['read', '已读'],
  ['pending', '待处理'],
];
/** A pending/failed image is never a visible grid cell. Source changes remount
 * the image so a prior decode cannot leak into another article or reparse. */
function InboxCoverImage({ source }: { source: string }) {
  const [state, setState] = React.useState<'pending' | 'ready' | 'failed'>('pending');
  if (state === 'failed') return null;
  return (
    <img
      className="r6-cover"
      src={source}
      alt=""
      decoding="async"
      hidden={state !== 'ready'}
      onError={() => setState('failed')}
      onLoad={(event) => {
        const image = event.currentTarget;
        void image.decode().then(
          () => {
            if (image.isConnected)
              setState((previous) => previous === 'failed' || image.naturalWidth <= 0 || image.naturalHeight <= 0 ? 'failed' : 'ready');
          },
          () => {
            if (image.isConnected) setState('failed');
          },
        );
      }}
    />
  );
}

function InboxCover({ article }: { article: ReadingArticle }) {
  let source: string | null;
  try {
    source = coverSource(article);
  } catch {
    return null;
  }
  return source ? <InboxCoverImage key={source} source={source} /> : null;
}

export function InboxLibrary({
  model,
  onExport,
}: {
  model: ReadingModel;
  onExport: (id: string, anchor: { x: number; y: number }) => void;
}) {
  const [items, setItems] = React.useState(shelves),
    [prefs, setPrefs] = React.useState(preferences),
    [folder, setFolder] = React.useState(''),
    [filter, setFilter] = React.useState('all'),
    [search, setSearch] = React.useState(''),
    [from, setFrom] = React.useState(''),
    [to, setTo] = React.useState('');
  const [picker, setPicker] = React.useState<string | null>(null),
    [date, setDate] = React.useState(false),
    [menu, setMenu] = React.useState(''),
    [paused, setPaused] = React.useState(
      () => localStorage.getItem('virgo.reading.queue-paused') === '1',
    ),
    [searchIcon, setSearchIcon] = React.useState(false),
    [expand, setExpand] = React.useState(false);
  const online=model.online;
  const [shelfError, setShelfError] = React.useState('');
  const bar = React.useRef<HTMLDivElement>(null),
    fixed = React.useRef<HTMLDivElement>(null),
    input = React.useRef<HTMLInputElement>(null);
  React.useEffect(() => {
    const folders = () => setItems(shelves()),
      changed = () => setPrefs(preferences());
    window.addEventListener('virgo:shelves', folders);
    void refreshShelves().catch(() =>
      setShelfError('读取本机目录失败，请重新打开收件箱。'),
    );
    window.addEventListener('virgo:library-view', changed);
    return () => {
      window.removeEventListener('virgo:shelves', folders);
      window.removeEventListener('virgo:library-view', changed);
    };
  }, []);
  React.useLayoutEffect(() => {
    if (!bar.current || !fixed.current) return;
    const resize = () =>
      setSearchIcon(
        bar.current!.clientWidth - fixed.current!.offsetWidth - 8 <= 2.5 * 44,
      );
    const ro = new ResizeObserver(resize);
    ro.observe(bar.current);
    ro.observe(fixed.current);
    resize();
    return () => ro.disconnect();
  }, []);
  React.useEffect(() => {
    if (expand) input.current?.focus();
  }, [expand]);
  React.useEffect(() => {
    if (!menu && !date) return;
    const close = (e: PointerEvent) => {
      if (!(e.target as Element)?.closest('[data-r6-menu]')) {
        setMenu('');
        setDate(false);
      }
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setMenu('');
        setDate(false);
      }
    };
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', key);
    };
  }, [menu, date]);
  const change = (p: Partial<typeof prefs>) =>
      savePreferences({ ...prefs, ...p }),
    rows = visibleArticles(
      model.articles,
      items.find((i) => i.id === folder),
      filter,
      search,
      from,
      to,
      prefs.order,
    );
  const groups = new Map<string, ReadingArticle[]>();
  for (const a of rows) {
    const g = prefs.grouped ? localDay(a.added_at) : '';
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g)!.push(a);
  }
  const pending = model.articles.filter(
      (a) => a.kind === 'article' && a.parse_status === 'pending',
    ),
    failed = model.articles.filter(
      (a) => a.kind === 'article' && a.parse_status === 'failed',
    );
  const pause = () => {
    localStorage.setItem('virgo.reading.queue-paused', paused ? '0' : '1');
    setPaused(!paused);
    window.dispatchEvent(new Event('virgo:queue-change'));
  };
  const retry = async () => {
    for (const a of failed) await model.retryParse(a.id);
  };
  const erase = async (article:ReadingArticle) => {
    if(!(await confirmAction("删除这篇文章？",`从本机阅读库移除「${article.title}」及其标记。已导出的文件不受影响。`,"删除")))return;
    const id = article.id;
    if (await model.remove(id)) {
      clearExportRecord(id);
      await articleRemovedFromShelves(id).catch(() =>
        setShelfError('目录未刷新，请重新打开收件箱。'),
      );
    }
  };
  return (
    <div className={'r6-library ' + prefs.density} data-testid="r6-library">
      {shelfError && <p role="alert">{shelfError}</p>}
      {(!online || paused || pending.length + failed.length > 0) && (
        <div className="r6-queue">
          <span>
            {!online
              ? '离线 · 已保存到本机'
              : paused
                ? '队列已暂停'
                : '解析队列'}{' '}
            · 待处理 {pending.length} · 失败 {failed.length}
          </span>
          <button onClick={pause}>{paused ? '恢复' : '暂停'}</button>
          {failed.length > 0 && (
            <button disabled={!online || paused} onClick={() => void retry()}>
              重试失败
            </button>
          )}
        </div>
      )}
      <InboxShelfRail
        items={items}
        active={folder}
        min={prefs.minRows}
        max={prefs.rows}
        select={setFolder}
        create={() => setPicker('')}
      />
      <div className="r6-toolbar">
        <div className="r6-states">
          {states.map(([id, label]) => (
            <button
              key={id}
              aria-pressed={filter === id}
              onClick={() => setFilter(id)}
            >
              {label}
            </button>
          ))}
        </div>
        <div className={'r6-tools' + (expand ? ' expanded' : '')} ref={bar}>
          {searchIcon && !expand ? (
            <button
              className="r6-search-glyph"
              aria-label="搜索文章"
              onClick={() => setExpand(true)}
            >
              <SearchGlyph />
            </button>
          ) : (
            <label className="r6-search">
              <SearchGlyph />
              <input
                ref={input}
                type="search"
                value={search}
                aria-label="搜索文章"
                placeholder="搜索文章"
                onChange={(e) => setSearch(e.target.value)}
                onBlur={() => {
                  if (!search) setExpand(false);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    setSearch('');
                    setExpand(false);
                    input.current?.blur();
                  }
                }}
              />
            </label>
          )}
          <div ref={fixed} className="r6-fixed">
            <select
              aria-label="排序"
              value={prefs.order}
              onChange={(e) =>
                change({ order: e.target.value as typeof prefs.order })
              }
            >
              <option value="new">最新</option>
              <option value="old">最早</option>
              <option value="title">标题</option>
              <option value="progress">进度</option>
            </select>
            <div data-r6-menu>
              <button
                aria-label="日期"
                aria-expanded={date}
                onClick={() => {
                  setDate(!date);
                  setMenu('');
                }}
              >
                <Icon name="calendar" />
                <span>日期</span>
              </button>
              {date && (
                <div className="r6-pop">
                  <label>
                    从
                    <input
                      type="date"
                      value={from}
                      max={to || undefined}
                      onChange={(e) => setFrom(e.target.value)}
                    />
                  </label>
                  <label>
                    至
                    <input
                      type="date"
                      value={to}
                      min={from || undefined}
                      onChange={(e) => setTo(e.target.value)}
                    />
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={prefs.grouped}
                      onChange={(e) => change({ grouped: e.target.checked })}
                    />
                    按日期分组
                  </label>
                  <button
                    onClick={() => {
                      setFrom('');
                      setTo('');
                    }}
                  >
                    清除日期筛选
                  </button>
                </div>
              )}
            </div>
            <button
              aria-label="切换紧凑程度"
              aria-pressed={prefs.density === 'compact'}
              onClick={() =>
                change({
                  density:
                    prefs.density === 'compact' ? 'comfortable' : 'compact',
                })
              }
            >
              <Icon name="capture" />
              <span>{prefs.density === 'compact' ? '紧凑' : '舒适'}</span>
            </button>
            <button
              aria-label="切换列表与网格"
              onClick={() =>
                change({ layout: prefs.layout === 'list' ? 'grid' : 'list' })
              }
            >
              <Icon name={prefs.layout === 'list' ? 'grid' : 'board'} />
              <span>{prefs.layout === 'list' ? '网格' : '列表'}</span>
            </button>
          </div>
        </div>
      </div>
      {model.loading ? (
        <p role="status">正在读取…</p>
      ) : !rows.length ? (
        <p className="r6-empty">
          {model.articles.some((a) => a.kind === 'article')
            ? '没有符合条件的文章'
            : '还没有文章，保存第一个链接。'}
        </p>
      ) : (
        [...groups].map(([g, entries]) => (
          <section key={g}>
            {g && (
              <h3>
                {g === localDay(Date.now()) ? '今天' : g}{' '}
                <small>{entries.length}</small>
              </h3>
            )}
            <div className={'r6-results ' + prefs.layout}>
              {entries.map((a) => {
                const tags = items.filter((s) => s.articles.includes(a.id)),
                  state = readingState(a),
                  busy = model.busy.has(a.id),
                  disabled =
                    a.parse_status === 'pending' || a.parse_status === 'failed';
                const saved = isAndroidRuntime() ? getExportRecord(a.id) : null;
                const secondary = (
                  <>
                    <button
                      onClick={() => {
                        void model.setRead(a.id, state !== 'read');
                        setMenu('');
                      }}
                      disabled={disabled}
                    >
                      标为{state === 'read' ? '未读' : '已读'}
                    </button>
                    <button
                      onClick={(e) => {
                        const r = e.currentTarget.getBoundingClientRect();
                        onExport(a.id, { x: r.left, y: r.bottom });
                        setMenu('');
                      }}
                      disabled={disabled}
                    >
                      另存为
                    </button>
                    <button
                      disabled={busy || !online || paused}
                      onClick={() => {
                        void model.retryParse(a.id);
                        setMenu('');
                      }}
                    >
                      重新解析
                    </button>
                    {saved && (
                      <MobileSavedActions
                        record={saved}
                        onResave={() => {
                          const r = bar.current?.getBoundingClientRect();
                          onExport(a.id, {
                            x: r?.left ?? 8,
                            y: r?.bottom ?? 48,
                          });
                          setMenu('');
                        }}
                      />
                    )}
                  </>
                );
                return (
                  <article
                    data-testid="reading-card"
                    data-article={a.id}
                    data-parse-status={a.parse_status}
                    className="r6-card"
                    key={a.id}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onExport(a.id, { x: e.clientX, y: e.clientY });
                    }}
                  >
                    <button
                      className="r6-read"
                      onClick={() => void model.openArticle(a.id)}
                      disabled={busy || model.opening === a.id}
                      aria-label={'阅读：' + a.title}
                    >
                      <InboxCover key={a.id} article={a} />
                      <span className="r6-read-copy">
                        <strong>{a.title}</strong>
                        <span>
                          {a.site_name || hostOf(a.url)} ·{' '}
                          {new Date(a.added_at).toLocaleTimeString('zh-CN', {
                            hour: '2-digit',
                            minute: '2-digit',
                          })}{' '}
                          ·{' '}
                          {disabled
                            ? a.parse_status === 'pending'
                              ? '待解析'
                              : '解析失败'
                            : state === 'read'
                              ? '已读'
                              : state === 'reading'
                                ? '阅读中 ' + a.progress_percent + '%'
                                : '未读'}
                        </span>
                        {a.parse_error && <small>{a.parse_error}</small>}
                      </span>
                    </button>
                    <div className="r6-bottom">
                      <div className="r6-tags">
                        <div className="r6-visible-tags">
                          {tags.map((s) => (
                            <button
                              key={s.id}
                              className="r6-tag"
                              title={s.label}
                              onClick={() => setFolder(s.id)}
                            >
                              <span>{s.label}</span>
                            </button>
                          ))}
                        </div>
                        <button
                          aria-label="添加文章到目录"
                          title="添加文章到目录"
                          onClick={() => setPicker(a.id)}
                        >
                          <FolderPlus />
                        </button>
                      </div>
                      <div className="r6-actions">
                        <ArticleQuickActions id={a.id} url={a.url} />
                        <div className="r6-secondary">{secondary}</div>
                        <button
                          className="r6-danger"
                          title="删除"
                          aria-label={'删除：' + a.title}
                          onClick={() => void erase(a)}
                        >
                          <Icon name="trash" />
                        </button>
                        <div className="r6-more" data-r6-menu>
                          <button
                            aria-label="更多操作"
                            onClick={() => {
                              setMenu(menu === a.id ? '' : a.id);
                              setDate(false);
                            }}
                          >
                            <Icon name="more" />
                          </button>
                          {menu === a.id && (
                            <div className="r6-pop">{secondary}</div>
                          )}
                        </div>
                      </div>
                    </div>
                  </article>
                );
              })}
            </div>
          </section>
        ))
      )}
      {picker !== null && (
        <ShelfPicker id={picker || undefined} onClose={() => setPicker(null)} />
      )}

    </div>
  );
}
function SearchGlyph() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      aria-hidden="true"
    >
      <circle cx="10" cy="10" r="6" />
      <path d="m15 15 6 6" />
    </svg>
  );
}
