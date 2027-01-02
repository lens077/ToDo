import * as React from 'react';
import { isAndroidRuntime } from '../lib/platform';
import {
  filterArticles,
  normalizeInputUrl,
  reading,
  unfinishedCount,
  type AnnotationInput,
  type ReadingAnnotation,
  type ReadingArticle,
  type ReadingArticleDetail,
  type ReadingFilter,
  type ReadingNetworkRoute,
} from '../lib/reading';
import { onSyncEvents } from '../lib/readingSync';

export interface BatchState {
  running: boolean;
  total: number;
  done: number;
  ok: number;
  failed: number;
  current: string | null;
}

const BATCH_IDLE: BatchState = { running: false, total: 0, done: 0, ok: 0, failed: 0, current: null };

export interface BatchError {
  url: string;
  message: string;
}

/**
 * The library as the app sees it: one list read on demand, the article the
 * reader is showing, and the writes that keep both in step. Progress writes
 * happen on leave / blur, not on every scroll, so the list only ever shows a
 * position the reader actually settled on.
 */
/** 收件箱的类型维（A′）：all=文章+随记混排，可与阅读状态维叠加。 */
export type InboxKindFilter = 'all' | 'article' | 'note';

export function useReading() {
  const [online,setOnline]=React.useState(()=>!isAndroidRuntime() && navigator.onLine);
  const [articles, setArticles] = React.useState<ReadingArticle[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [error, setError] = React.useState<string | null>(null);
  const [filter, setFilter] = React.useState<ReadingFilter>('all');
  const [kindFilter, setKindFilter] = React.useState<InboxKindFilter>('all');
  const [adding, setAdding] = React.useState(false);
  const [addError, setAddError] = React.useState<string | null>(null);
  const [addNotice, setAddNotice] = React.useState<string | null>(null);
  const [batch, setBatch] = React.useState<BatchState>(BATCH_IDLE);
  const [batchErrors, setBatchErrors] = React.useState<BatchError[]>([]);
  const [busy, setBusy] = React.useState<Set<string>>(() => new Set());
  const [open, setOpen] = React.useState<ReadingArticleDetail | null>(null);
  const [opening, setOpening] = React.useState<string | null>(null);
  const readSequence = React.useRef(0);
  const activeListRequest = React.useRef<number | null>(null);
  // A reader opening owns its requests before its first detail is rendered.
  // A later opening (even of the same ID) or close invalidates every older GET.
  const readerTarget = React.useRef<{ id: string; request: number } | null>(null);
  const parsedReady = React.useRef<Promise<void>>(Promise.resolve());
  const loadReaderDetail = React.useCallback(async (
    target: { id: string; request: number },
    reportError = true,
  ) => {
    const request = ++target.request;
    const isCurrent = () => readerTarget.current === target && target.request === request;
    try {
      const detail = await reading.get(target.id);
      if (!isCurrent()) return;
      // A periodic peek that is still pending must not reset the reader's
      // draft context or local progress just because IPC returned a new object.
      if (!reportError && detail.parse_status === 'pending') return;
      setOpen(detail);
      setError(null);
    } catch (caught) {
      if (isCurrent() && reportError) setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      if (isCurrent()) setOpening(null);
    }
  }, []);

  const refresh = React.useCallback(async () => {
    const request = ++readSequence.current;
    activeListRequest.current = request;
    try {
      const list = await reading.list();
      if (request !== readSequence.current) return;
      setArticles(list);
      setError(null);
    } catch (caught) {
      if (request !== readSequence.current) return;
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      if (activeListRequest.current === request) activeListRequest.current = null;
      if (request === readSequence.current) setLoading(false);
    }
  }, []);

  // A list IPC can have read a snapshot before a local write committed, yet
  // finish after that write. Do not let that older snapshot replace the UI.
  // If a read overlaps, re-read the authoritative local store after the write
  // so remote additions already committed locally are not lost from the view.
  const commitListMutation = React.useCallback((update: React.SetStateAction<ReadingArticle[]>) => {
    const overlappingRead = activeListRequest.current !== null;
    ++readSequence.current;
    setArticles(update);
    if (overlappingRead) void refresh();
  }, [refresh]);

  React.useEffect(() => {
    void refresh();
    let cancelled = false;
    let stop: (() => void) | undefined;
    const ready = reading.onParsed((event) => {
      if (cancelled) return;
      void refresh();
      const target = readerTarget.current;
      // The event can precede the first get() response. Address the requested
      // reader, not the last render, and use the newest detail request only.
      if (target?.id === event.id) void loadReaderDetail(target);
    }).then((unlisten) => {
      if (cancelled) unlisten();
      else stop = unlisten;
    }).catch(() => {});
    parsedReady.current = ready;
    // Start resumed parses only after subscribing, so even an immediate result
    // has an observer. On registration failure, pending-reader reconciliation
    // below still rechecks the authoritative store.
    let transitions = Promise.resolve();
    let lastEnabled:boolean|undefined;
    let checking=false;
    const updateNetwork = () => {
      if(checking)return; checking=true;
      // Serialize rapid offline/online and pause events before draining.
      transitions = transitions.then(async () => {
        if (cancelled) return;
        const available=await reading.networkOnline();
        if(cancelled)return;
        setOnline(available);
        const enabled = available && localStorage.getItem('virgo.reading.queue-paused') !== '1';
        if(enabled !== lastEnabled){
          await reading.setParseEnabled(enabled);
          lastEnabled=enabled;
          if (enabled && !cancelled) await reading.resumePending();
        }
      }).catch(() => {}).finally(()=>{checking=false;});
    };
    window.addEventListener('online', updateNetwork);
    window.addEventListener('offline', updateNetwork);
    window.addEventListener('virgo:queue-change', updateNetwork);
    const checkTimer=isAndroidRuntime()?window.setInterval(updateNetwork,2000):undefined;
    document.addEventListener('visibilitychange',updateNetwork);
    void ready.then(updateNetwork);
    return () => {
      if(checkTimer!==undefined)clearInterval(checkTimer);
      document.removeEventListener('visibilitychange',updateNetwork);
      cancelled = true;
      window.removeEventListener('online', updateNetwork);
      window.removeEventListener('offline', updateNetwork);
      window.removeEventListener('virgo:queue-change', updateNetwork);
      stop?.();
    };
  }, [refresh, loadReaderDetail]);

  // A suspended WebView can miss a transient event. Reconcile only the one
  // open pending article, not the whole library; stop at either terminal state.
  // Never start a second periodic read before the previous one settles.
  React.useEffect(() => {
    if (open?.parse_status !== 'pending') return;
    const target = readerTarget.current;
    if (!target || target.id !== open.id) return;
    let stopped = false;
    let timer: number | undefined;
    let inFlight = false;
    const poll = async () => {
      if (stopped || readerTarget.current !== target || inFlight || document.visibilityState === 'hidden') return;
      inFlight = true;
      try {
        await loadReaderDetail(target, false);
      } finally {
        inFlight = false;
      }
    };
    const schedule = () => {
      timer = window.setTimeout(async () => {
        await poll();
        if (!stopped) schedule();
      }, 2000);
    };
    const onVisible = () => { if (document.visibilityState === 'visible') void poll(); };
    schedule();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      stopped = true;
      if (timer !== undefined) window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [open?.id, open?.parse_status, loadReaderDetail]);

  // SSE 自动对账拉到新条目时也要刷新：它可能发生在别的视图里，
  // 那时阅读视图并未挂载，不能只依赖 SyncControl 的监听。
  React.useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    void onSyncEvents({
      onSynced: (report) => {
        if (!disposed && report.pulled > 0) void refresh();
      },
    }).then((unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    }).catch(() => {});
    return () => { disposed = true; stop?.(); };
  }, [refresh]);

  const mark = React.useCallback((id: string, on: boolean) => {
    setBusy((current) => {
      const next = new Set(current);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const replaceSummary = React.useCallback((summary: ReadingArticle) => {
    commitListMutation((current) => current.map((article) => (article.id === summary.id ? summary : article)));
    setOpen((current) => (current && current.id === summary.id ? { ...current, ...summary } : current));
  }, [commitListMutation]);

  const importBrowserPage = React.useCallback(async (url: string, html: string): Promise<boolean> => {
    setAdding(true);
    setAddError(null);
    setAddNotice(null);
    try {
      const detail = await reading.importBrowserPage(url, html);
      commitListMutation((current) => {
        const { content_html: _h, markdown: _m, image_dir: _d, annotations: _a, ...summary } = detail;
        return [summary, ...current.filter((article) => article.id !== summary.id)];
      });
      return true;
    } catch (caught) {
      setAddError(caught instanceof Error ? caught.message : String(caught));
      return false;
    } finally {
      setAdding(false);
    }
  }, [commitListMutation]);

  const addBatch = React.useCallback(async (urls: string[], route: ReadingNetworkRoute = 'auto'): Promise<BatchError[]> => {
    if (urls.length === 0) return [];
    setBatchErrors([]);
    setBatch({ running: true, total: urls.length, done: 0, ok: 0, failed: 0, current: urls[0] });
    const added: ReadingArticle[] = [];
    const failures: BatchError[] = [];
    for (const url of urls) {
      try {
        added.push(await reading.quickAdd(url, route));
      } catch (caught) {
        failures.push({ url, message: caught instanceof Error ? caught.message : String(caught) });
      }
    }
    commitListMutation((current) => {
      const fresh = new Set(added.map((article) => article.id));
      // 后加入的 added_at 更大，排在前面。
      return [...new Map(added.map(article => [article.id, article])).values()].reverse().concat(current.filter(article => !fresh.has(article.id)));
    });
    setBatchErrors(failures);
    setBatch({
      running: false,
      total: urls.length,
      done: urls.length,
      ok: added.length,
      failed: failures.length,
      current: null,
    });
    return failures;
  }, [commitListMutation]);

  /** 秒回：先把链接放进列表，正文由 Rust 后台抓取，解析状态随事件更新。 */
  const add = React.useCallback(async (raw: string, route: ReadingNetworkRoute = 'auto'): Promise<boolean> => {
    const url = normalizeInputUrl(raw);
    if (!url) {
      setAddError('请输入完整的 http/https 链接');
      return false;
    }
    setAdding(true);
    setAddError(null);
    setAddNotice(null);
    try {
      const article = await reading.quickAdd(url, route);
      commitListMutation((current) => [article, ...current.filter((item) => item.id !== article.id)]);
      return true;
    } catch (caught) {
      setAddError(caught instanceof Error ? caught.message : String(caught));
      return false;
    } finally {
      setAdding(false);
    }
  }, [commitListMutation]);

  /** 存入随记（统一收件箱 A′）：识别为非链接的文本走这里，Markdown 直存。 */
  const noteAppend = React.useCallback(async (markdown: string): Promise<boolean> => {
    if (!markdown.trim()) {
      setAddError('随记内容为空');
      return false;
    }
    setAdding(true);
    setAddError(null);
    setAddNotice(null);
    try {
      const detail = await reading.noteAppend(markdown);
      commitListMutation((current) => {
        const { content_html: _h, markdown: _m, image_dir: _d, annotations: _a, ...summary } = detail;
        return [summary, ...current.filter((article) => article.id !== summary.id)];
      });
      return true;
    } catch (caught) {
      setAddError(caught instanceof Error ? caught.message : String(caught));
      return false;
    } finally {
      setAdding(false);
    }
  }, [commitListMutation]);

  /** 编辑随记：整篇重渲染并刷新 updated_at。 */
  const noteUpdate = React.useCallback(async (id: string, markdown: string, expected?: string,revision?:import('../lib/noteDraft').RichRevision): Promise<boolean> => {
    mark(id, true);
    try {
      const detail = await reading.noteUpdate(id, markdown, expected,revision);
      if (detail.markdown !== markdown) throw new Error('保存返回的内容与当前文字不一致，请重新打开核实。');
      const { content_html: _h, markdown: _m, image_dir: _d, annotations: _a, ...summary } = detail;
      commitListMutation((current) => current.map((article) => (article.id === summary.id ? summary : article)));
      return true;
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
      return false;
    } finally {
      mark(id, false);
    }
  }, [mark, commitListMutation]);

  /** 打开本地文件导入：html/md → 文章，txt → 随记；去重回跳已有条目。 */
  const importFile = React.useCallback(async (path: string): Promise<boolean> => {
    setAdding(true);
    setAddError(null);
    setAddNotice(null);
    try {
      const detail = await reading.importFile(path);
      commitListMutation((current) => {
        const { content_html: _h, markdown: _m, image_dir: _d, annotations: _a, ...summary } = detail;
        return [summary, ...current.filter((article) => article.id !== summary.id)];
      });
      return true;
    } catch (caught) {
      setAddError(caught instanceof Error ? caught.message : String(caught));
      return false;
    } finally {
      setAdding(false);
    }
  }, [commitListMutation]);

  /** 随记编辑抽屉取正文：不进阅读页（随记没有阅读页）。 */
  const getDetail = React.useCallback(async (id: string): Promise<ReadingArticleDetail> => {
    return reading.get(id);
  }, []);

  /** 解析失败后重试：行立即回到「解析中」，结果由 reading://parsed 事件带回。 */
  const retryParse = React.useCallback(
    async (id: string, route?: ReadingNetworkRoute) => {
      mark(id, true);
      try {
        replaceSummary(await reading.retryParse(id, route));
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
      } finally {
        mark(id, false);
      }
    },
    [mark, replaceSummary],
  );

  const openArticle = React.useCallback(async (id: string) => {
    const target = { id, request: 0 };
    readerTarget.current = target;
    setOpening(id);
    // Subscribe before the first GET; an earlier parse is already on disk.
    await parsedReady.current;
    if (readerTarget.current !== target || target.request !== 0) return;
    await loadReaderDetail(target);
  }, [loadReaderDetail]);

  const closeArticle = React.useCallback(() => {
    readerTarget.current = null;
    setOpening(null);
    setOpen(null);
    void refresh();
  }, [refresh]);

  const saveProgress = React.useCallback(
    async (id: string, percent: number, anchor: string | null) => {
      try {
        replaceSummary(await reading.setProgress(id, percent, anchor));
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
      }
    },
    [replaceSummary],
  );

  const setRead = React.useCallback(
    async (id: string, read: boolean) => {
      mark(id, true);
      try {
        replaceSummary(await reading.setRead(id, read));
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
      } finally {
        mark(id, false);
      }
    },
    [mark, replaceSummary],
  );

  const remove = React.useCallback(
    async (id: string) => {
      mark(id, true);
      try {
        await reading.remove(id);
        commitListMutation((current) => current.filter((article) => article.id !== id));
        if (readerTarget.current?.id === id) {
          readerTarget.current = null;
          setOpening(null);
        }
        setOpen((current) => (current && current.id === id ? null : current));
        return true;
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
        return false;
      } finally {
        mark(id, false);
      }
    },
    [mark, commitListMutation],
  );

  const upsertAnnotation = React.useCallback(
    async (input: AnnotationInput): Promise<ReadingAnnotation | null> => {
      try {
        const saved = await reading.upsertAnnotation(input);
        setOpen((current) => {
          if (!current || current.id !== input.article_id) return current;
          const others = current.annotations.filter((item) => item.id !== saved.id);
          const annotations = [...others, saved].sort((a, b) => a.start - b.start || a.created_at - b.created_at);
          return { ...current, annotations, annotation_count: annotations.length };
        });
        return saved;
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
        return null;
      }
    },
    [],
  );

  const deleteAnnotation = React.useCallback(async (articleId: string, id: string) => {
    try {
      await reading.deleteAnnotation(articleId, id);
      setOpen((current) => {
        if (!current || current.id !== articleId) return current;
        const annotations = current.annotations.filter((item) => item.id !== id);
        return { ...current, annotations, annotation_count: annotations.length };
      });
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  }, []);

  const visible = React.useMemo(() => {
    const byState = filterArticles(articles, filter);
    if (kindFilter === 'all') return byState;
    return byState.filter((article) => article.kind === kindFilter);
  }, [articles, filter, kindFilter]);
  const badge = React.useMemo(() => unfinishedCount(articles), [articles]);

  return {
    online,
    articles,
    visible,
    badge,
    loading,
    error,
    filter,
    setFilter,
    kindFilter,
    setKindFilter,
    adding,
    addError,
    addNotice,
    clearAddError: () => {
      setAddError(null);
      setAddNotice(null);
    },
    busy,
    open,
    opening,
    refresh,
    add,
    noteAppend,
    noteUpdate,
    importFile,
    getDetail,
    importBrowserPage,
    addBatch,
    retryParse,
    batch,
    batchErrors,
    openArticle,
    closeArticle,
    /** Replaces the open detail (e.g. after a context save or re-fetch). */
    applyDetail: (next: ReadingArticleDetail) => {
      setOpen((current) => (current && current.id === next.id ? next : current));
    },
    saveProgress,
    setRead,
    remove,
    upsertAnnotation,
    deleteAnnotation,
  };
}

export type ReadingModel = ReturnType<typeof useReading>;
