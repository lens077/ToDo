import { ArticleQuickActions, ShelfPicker, FolderPlus } from './InboxArticleActions';
import * as React from 'react';
import { createTextAnnotator, type TextAnnotation, type TextAnnotator } from '@recogito/text-annotator';
import type { ReadingModel } from '../hooks/useReading';
import { absoluteTime, relativeTime } from '../lib/ai';
import { desktop } from '../lib/desktop';
import {
  anchorFromScroll,
  hostOf,
  numberBlocks,
  parseAnchor,
  percentFromScroll,
  readingState,
  resolveImageSources,
  shouldOfferResume,
  type ReadingAnnotation,
  type ReadingArticleDetail,
} from '../lib/reading';
import { ReadingContextPanel } from './ReadingContextPanel';
import { Icon } from './Icon';
import { ImageLightbox } from './ImageLightbox';
import { SubViewHeader } from './SubViewHeader';
import { useAppSettings } from '../lib/appSettings';
import { isWechatArticleHref, linkifyBareUrls, markWechatArticleLinks, wechatArticleHrefUrl } from '../lib/links';
import { useLinkMenu } from '../lib/linkMenu';
import { isAndroidRuntime } from '../lib/platform';
import { WechatLinkDialog } from './WechatLinkDialog';

interface ReaderViewProps {
  detail: ReadingArticleDetail;
  model: ReadingModel;
}

/** Progress is written this long after the last scroll, and on leave. */
const IDLE_SAVE_MS = 2500;

const HIGHLIGHT_FILL = '#f5a524';

interface Toolbar {
  id: string;
  quote: string;
  top: number;
  left: number;
  pending: boolean;
}

interface PendingSelection {
  quote: string;
  start: number;
  end: number;
  top: number;
  left: number;
}

/**
 * A stored annotation as recogito wants it. Offsets are trusted when they
 * still quote the same text; otherwise the quote is searched for, which is
 * what keeps the mock's quote-only samples and any drifted record usable.
 */
function toRecogito(annotation: ReadingAnnotation, text: string): TextAnnotation | null {
  let { start, end } = annotation;
  if (!(end > start && text.slice(start, end) === annotation.quote)) {
    const found = text.indexOf(annotation.quote);
    if (found < 0) return null;
    start = found;
    end = found + annotation.quote.length;
  }
  return {
    id: annotation.id,
    bodies: annotation.note
      ? [{ id: `${annotation.id}:note`, annotation: annotation.id, purpose: 'commenting', value: annotation.note }]
      : [],
    target: { annotation: annotation.id, selector: [{ quote: annotation.quote, start, end }] },
  };
}

function selectorOf(annotation: TextAnnotation): { quote: string; start: number; end: number } | null {
  const selector = annotation.target.selector[0];
  if (!selector || typeof selector.start !== 'number' || typeof selector.end !== 'number') return null;
  return { quote: selector.quote, start: selector.start, end: selector.end };
}

function rangeOf(annotation: TextAnnotation): Range | null {
  const selector = annotation.target.selector[0] as { range?: Range } | undefined;
  return selector?.range ?? null;
}

interface NoteCardProps {
  annotation: ReadingAnnotation;
  selected: boolean;
  editing: boolean;
  onSelect: () => void;
  onEdit: () => void;
  onCancel: () => void;
  onSave: (note: string) => Promise<void>;
  onDelete: () => void;
}

function NoteCard({ annotation, selected, editing, onSelect, onEdit, onCancel, onSave, onDelete }: NoteCardProps) {
  const [draft, setDraft] = React.useState(annotation.note);
  const [saving, setSaving] = React.useState(false);
  const textareaRef = React.useRef<HTMLTextAreaElement>(null);
  React.useEffect(() => {
    if (editing) {
      setDraft(annotation.note);
      textareaRef.current?.focus();
    }
  }, [editing, annotation.note]);

  const save = async () => {
    setSaving(true);
    try {
      await onSave(draft.trim());
    } finally {
      setSaving(false);
    }
  };

  // One time element for both states: the card's timestamp is a prop of the
  // footer, not a second copy that could drift from 编辑 to 收起.
  const stamp = (
    <time className="reader-note__time" dateTime={new Date(annotation.updated_at).toISOString()} title={absoluteTime(annotation.updated_at)}>
      {relativeTime(annotation.updated_at)}
    </time>
  );

  return (
    <article
      className={`reader-note${selected ? ' is-selected' : ''}${editing ? ' is-editing' : ''}`}
      data-testid="reader-note"
      data-annotation={annotation.id}
      aria-current={selected ? 'true' : undefined}
    >
      <button type="button" className="reader-note__quote" onClick={onSelect} title="在正文中定位">
        <q>{annotation.quote}</q>
      </button>
      {editing ? (
        <form
          className="reader-note__form"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <textarea
            ref={textareaRef}
            value={draft}
            rows={3}
            placeholder="写下你的想法…"
            aria-label="笔记内容"
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') onCancel();
              if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') void save();
            }}
          />
          <div className="reader-note__bar">
            {stamp}
            <div className="reader-note__actions">
              <button type="button" className="reader-note__tool reader-note__delete" disabled={saving} onClick={onDelete}>删除标记</button>
              <button type="button" className="reader-note__cancel" disabled={saving} onClick={onCancel}>取消</button>
              <button type="submit" className="reader-note__save" disabled={saving}>{saving ? '保存中…' : '保存'}</button>
            </div>
          </div>
        </form>
      ) : (
        <>
          {annotation.note && <p className="reader-note__text">{annotation.note}</p>}
          <div className="reader-note__bar">
            {stamp}
            <div className="reader-note__actions">
              <button type="button" className="reader-note__tool reader-note__delete" onClick={onDelete}>删除</button>
              {annotation.note ? (
                <button type="button" className="reader-note__tool" onClick={onEdit}>编辑</button>
              ) : (
                <button type="button" className="reader-note__tool reader-note__add" onClick={onEdit}>添加笔记</button>
              )}
            </div>
          </div>
        </>
      )}
    </article>
  );
}

/**
 * The reader switches from two columns to a bottom sheet at 1000px. The sheet
 * chrome (close button, scrim, toggle) is only rendered in that form — a
 * permanently visible toggle on a wide window would be a second, redundant way
 * to look at a pane that is already on screen.
 */
function useNarrowReader(): boolean {
  const query = '(max-width: 1000px)';
  const [narrow, setNarrow] = React.useState(() => window.matchMedia(query).matches);
  React.useEffect(() => {
    const list = window.matchMedia(query);
    const update = () => setNarrow(list.matches);
    update();
    list.addEventListener('change', update);
    return () => list.removeEventListener('change', update);
  }, []);
  return narrow;
}

export function ReaderView({ detail, model }: ReaderViewProps) {
  const paneRef = React.useRef<HTMLDivElement>(null);
  const paperRef = React.useRef<HTMLDivElement>(null);
  const bodyRef = React.useRef<HTMLDivElement>(null);
  const annotatorRef = React.useRef<TextAnnotator<TextAnnotation, TextAnnotation> | null>(null);
  const blocksRef = React.useRef<HTMLElement[]>([]);
  const positionRef = React.useRef<{ percent: number; anchor: string | null; interacted: boolean }>({
    percent: detail.progress_percent,
    anchor: detail.progress_anchor,
    interacted: false,
  });
  const savedRef = React.useRef<{ percent: number; anchor: string | null }>({
    percent: detail.progress_percent,
    anchor: detail.progress_anchor,
  });
  const idleTimer = React.useRef<number | null>(null);
  // Programmatic scrolls (restore, 从头开始) are not reading. Layout settling
  // may dispatch several scroll events for one restore; ignore the whole burst.
  const programmaticAt = React.useRef(0);
  const bannerBaseline = React.useRef(detail.progress_percent);
  const [livePercent, setLivePercent] = React.useState(detail.progress_percent);
  const [selectedId, setSelectedId] = React.useState<string | null>(null);
  const [editingId, setEditingId] = React.useState<string | null>(null);
  const [toolbar, setToolbar] = React.useState<Toolbar | null>(null);
  const [pendingSelection, setPendingSelection] = React.useState<PendingSelection | null>(null);
  const [lightbox, setLightbox] = React.useState<string | null>(null);
  const [settings] = useAppSettings();
  const [banner, setBanner] = React.useState<'resumed' | null>(null);
  const [copied, setCopied] = React.useState(false);
  // ≤1000px 的列宽下正文与笔记不再上下叠：笔记收进贴底的抽屉，正文独占
  // 高度。宽列里这个状态不参与布局，但保留着，切回窄列时恢复用户的偏好。
  const [sheetOpen, setSheetOpen] = React.useState(false);
  const narrow = useNarrowReader();
  // 抽屉开着时 Escape 先收抽屉（编辑中的草稿不动），再交给外层。
  React.useEffect(() => {
    if (!narrow || !sheetOpen) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      if ((event.target as HTMLElement | null)?.closest('textarea')) return;
      setSheetOpen(false);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [narrow, sheetOpen]);

  const state = readingState(detail);
  const annotations = detail.annotations;
  // 列表卡片上的「N 条笔记」数与页头不一致会让人以为丢了内容：两处都按
  // 「标记数 / 写了笔记的标记数」并列说明。
  const noteCount = annotations.filter((annotation) => annotation.note.trim().length > 0).length;
  // The latest annotations for the mount effect, which must not re-run when
  // a note is edited: re-mounting would drop the reader's scroll position.
  const annotationsRef = React.useRef(annotations);
  annotationsRef.current = annotations;
  const modelRef = React.useRef(model);
  modelRef.current = model;

  const flushProgress = React.useCallback(() => {
    const position = positionRef.current;
    if (!position.interacted) return;
    if (position.percent === savedRef.current.percent && position.anchor === savedRef.current.anchor) return;
    savedRef.current = { percent: position.percent, anchor: position.anchor };
    void modelRef.current.saveProgress(detail.id, position.percent, position.anchor);
  }, [detail.id]);

  // ── Mount: body, anchors, annotator, restore ─────────────────────────────
  React.useEffect(() => {
    const body = bodyRef.current;
    const pane = paneRef.current;
    if (!body || !pane) return undefined;
    // The first shared detail can be a pending placeholder. A later parse or
    // refetch changes this same article's HTML without changing its ID.
    if (!detail.content_html.trim()) return undefined;
    setPendingSelection(null);
    setToolbar(null);
    body.innerHTML = resolveImageSources(detail.content_html, detail.image_dir);
    linkifyBareUrls(body);
    // 微信文章内链打标：CSS 据此加书本图标，点击也走确认弹窗而不是外链菜单。
    markWechatArticleLinks(body);
    const blocks = numberBlocks(body);
    blocksRef.current = blocks;

    const annotator = createTextAnnotator<TextAnnotation, TextAnnotation>(body, {
      renderer: 'CSS_HIGHLIGHTS',
      annotatingEnabled: true,
      style: (_annotation, annotationState) => ({
        fill: HIGHLIGHT_FILL,
        fillOpacity: annotationState.selected ? 0.55 : 0.32,
        underlineColor: annotationState.selected ? '#b45309' : undefined,
        underlineThickness: annotationState.selected ? 2 : undefined,
        underlineOffset: 3,
      }),
    });
    annotatorRef.current = annotator;

    const text = body.textContent ?? '';
    const revived = annotationsRef.current
      .map((annotation) => toRecogito(annotation, text))
      .filter((annotation): annotation is TextAnnotation => annotation !== null);
    annotator.setAnnotations(revived);

    const showToolbar = (annotation: TextAnnotation) => {
      const range = rangeOf(annotation);
      const paper = paperRef.current;
      if (!range || !paper) return;
      const rect = range.getBoundingClientRect();
      const paperRect = paper.getBoundingClientRect();
      const selector = selectorOf(annotation);
      setToolbar({
        id: annotation.id,
        quote: selector?.quote ?? '',
        top: rect.top - paperRect.top,
        left: Math.max(8, Math.min(rect.left - paperRect.left + rect.width / 2, paperRect.width - 8)),
        pending: false,
      });
    };

    const onCreate = (annotation: TextAnnotation) => {
      const selector = selectorOf(annotation);
      const range = rangeOf(annotation);
      const paper = paperRef.current;
      if (!selector || !selector.quote.trim() || !range || !paper) {
        annotator.removeAnnotation(annotation.id);
        return;
      }
      const rect = range.getBoundingClientRect();
      const paperRect = paper.getBoundingClientRect();
      // Recogito creates a temporary annotation so the selected range remains
      // available while the user chooses 标记 / 标记并写笔记.
      annotator.removeAnnotation(annotation.id);
      setPendingSelection({
        ...selector,
        top: rect.top - paperRect.top,
        left: Math.max(8, Math.min(rect.left - paperRect.left + rect.width / 2, paperRect.width - 8)),
      });
    };
    const onUpdate = (annotation: TextAnnotation) => {
      const selector = selectorOf(annotation);
      if (!selector) return;
      const known = annotationsRef.current.find((item) => item.id === annotation.id);
      const note = known?.note ?? '';
      // Programmatic body syncs from the notes pane echo back here; only a
      // changed target is worth a write.
      if (known && known.quote === selector.quote && known.start === selector.start && known.end === selector.end) return;
      void modelRef.current.upsertAnnotation({ id: annotation.id, article_id: detail.id, ...selector, note });
    };
    const onDelete = (annotation: TextAnnotation) => {
      void modelRef.current.deleteAnnotation(detail.id, annotation.id);
      setToolbar((current) => (current?.id === annotation.id ? null : current));
    };
    const onSelectionChanged = (selected: TextAnnotation[]) => {
      const first = selected[0];
      setSelectedId(first ? first.id : null);
      if (!first) setToolbar(null);
    };
    const onClick = (annotation: TextAnnotation) => {
      showToolbar(annotation);
    };
    annotator.on('createAnnotation', onCreate);
    annotator.on('updateAnnotation', onUpdate);
    annotator.on('deleteAnnotation', onDelete);
    annotator.on('selectionChanged', onSelectionChanged);
    annotator.on('clickAnnotation', onClick);

    // Restore: anchor first, percentage as the fallback, top when unread.
    const previousPosition = positionRef.current;
    const position = previousPosition.interacted ? previousPosition : {
      percent: detail.progress_percent, anchor: detail.progress_anchor,
    };
    const anchorIndex = parseAnchor(position.anchor);
    const scrollTo = (top: number) => {
      const target = Math.max(0, Math.round(top));
      if (Math.abs(pane.scrollTop - target) < 2) return;
      programmaticAt.current = performance.now();
      pane.scrollTop = target;
    };
    const restore = () => {
      if (detail.read_at !== null || position.percent >= 100) {
        scrollTo(0);
        return;
      }
      if (anchorIndex !== null && blocks[anchorIndex]) {
        const block = blocks[anchorIndex];
        block.classList.add('reader-last-read');
        const offset = block.getBoundingClientRect().top - pane.getBoundingClientRect().top + pane.scrollTop;
        scrollTo(offset - 12);
      } else if (position.percent > 0) {
        scrollTo(((position.percent / 100) * pane.scrollHeight) - pane.clientHeight);
      }
      bannerBaseline.current = percentFromScroll(pane);
      if (!positionRef.current.interacted && shouldOfferResume(detail)) setBanner('resumed');
    };
    restore();
    // Images settle the layout after first paint; re-anchor once they do.
    const settle = window.setTimeout(() => { if (positionRef.current === previousPosition) restore(); }, 400);

    return () => {
      window.clearTimeout(settle);
      annotator.off('createAnnotation', onCreate);
      annotator.off('updateAnnotation', onUpdate);
      annotator.off('deleteAnnotation', onDelete);
      annotator.off('selectionChanged', onSelectionChanged);
      annotator.off('clickAnnotation', onClick);
      annotator.destroy();
      annotatorRef.current = null;
      blocksRef.current = [];
      body.innerHTML = '';
    };
    // Rebuild only when the actual content changes; note/progress edits keep the DOM and selection in place.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detail.id, detail.content_html, detail.image_dir]);

  // Notes edited in the side pane are pushed into the annotator's bodies so
  // its state (and any future export) stays whole.
  React.useEffect(() => {
    const annotator = annotatorRef.current;
    if (!annotator) return;
    for (const annotation of annotations) {
      const existing = annotator.getAnnotationById(annotation.id);
      if (!existing) continue;
      const value = existing.bodies[0]?.value ?? '';
      if (value !== annotation.note) {
        annotator.updateAnnotation({
          ...existing,
          bodies: annotation.note
            ? [{ id: `${annotation.id}:note`, annotation: annotation.id, purpose: 'commenting', value: annotation.note }]
            : [],
        });
      }
    }
  }, [annotations]);

  // ── Progress tracking ───────────────────────────────────────────────────
  React.useEffect(() => {
    const pane = paneRef.current;
    if (!pane) return undefined;
    let frame: number | null = null;
    const measure = () => {
      frame = null;
      // A stub has no readable position; scrolling its context is not reading.
      if (!bodyRef.current?.innerHTML.trim()) return;
      if (programmaticAt.current && performance.now() - programmaticAt.current < 200) return;
      programmaticAt.current = 0;
      const percent = percentFromScroll(pane);
      const anchor = anchorFromScroll(blocksRef.current, pane);
      positionRef.current = { percent, anchor, interacted: true };
      setLivePercent(percent);
      setBanner((current) => (current && Math.abs(percent - bannerBaseline.current) > 15 ? null : current));
      if (idleTimer.current !== null) window.clearTimeout(idleTimer.current);
      idleTimer.current = window.setTimeout(flushProgress, IDLE_SAVE_MS);
    };
    const onScroll = () => {
      if (frame === null) frame = window.requestAnimationFrame(measure);
    };
    const onHide = () => {
      if (document.visibilityState === 'hidden') flushProgress();
    };
    pane.addEventListener('scroll', onScroll, { passive: true });
    document.addEventListener('visibilitychange', onHide);
    window.addEventListener('blur', flushProgress);
    return () => {
      pane.removeEventListener('scroll', onScroll);
      document.removeEventListener('visibilitychange', onHide);
      window.removeEventListener('blur', flushProgress);
      if (frame !== null) window.cancelAnimationFrame(frame);
      if (idleTimer.current !== null) window.clearTimeout(idleTimer.current);
      flushProgress();
    };
  }, [detail.id, flushProgress]);

  // ── Actions ─────────────────────────────────────────────────────────────
  // 在正文里点中标记时，笔记抽屉若开着就留在原地（用户正在对照），否则
  // 让正文拿到焦点，不替他弹出抽屉。
  const focusAnnotation = (id: string) => {
    const annotator = annotatorRef.current;
    if (!annotator) return;
    annotator.setSelected(id);
    if (!sheetOpen) annotator.scrollIntoView(id, paneRef.current ?? undefined);
    setSelectedId(id);
    setToolbar(null);
  };

  const removeAnnotation = (id: string) => {
    // The annotator's deleteAnnotation event carries the write to the store.
    annotatorRef.current?.removeAnnotation(id);
    setToolbar(null);
    if (editingId === id) setEditingId(null);
  };

  const commitSelection = (withNote: boolean) => {
    if (!pendingSelection) return;
    const id = `annotation-${Date.now().toString(36)}`;
    const { quote, start, end } = pendingSelection;
    void model.upsertAnnotation({ id, article_id: detail.id, quote, start, end, note: '' });
    annotatorRef.current?.addAnnotation({
      id,
      bodies: [],
      target: { annotation: id, selector: [{ quote, start, end }] },
    });
    setSelectedId(id);
    setToolbar({ ...pendingSelection, id, pending: false });
    setPendingSelection(null);
    if (withNote) setEditingId(id);
  };

  const saveNote = async (annotation: ReadingAnnotation, note: string) => {
    await model.upsertAnnotation({
      id: annotation.id,
      article_id: detail.id,
      quote: annotation.quote,
      start: annotation.start,
      end: annotation.end,
      note,
    });
    setEditingId(null);
  };

  const beginNote = (id: string) => {
    setToolbar(null);
    setEditingId(id);
    setSelectedId(id);
    window.setTimeout(() => {
      document.querySelector<HTMLElement>(`[data-annotation="${id}"]`)?.scrollIntoView({ block: 'nearest' });
    }, 0);
  };

  const articleLinks = useLinkMenu();
  // 待确认的微信文章内链（归一化后的绝对地址）；null 表示弹窗关闭。
  const [wxLink, setWxLink] = React.useState<string | null>(null);

  const handleArticleLink = (event: React.MouseEvent<HTMLDivElement>) => {
    // 正文图片点击 → 全屏放大（A′ 验收：竖屏看正文截图太小）。图片在链接内时
    // 优先放大图、不触发链接跳转。
    const imgTarget = (event.target as HTMLElement).closest('img');
    if (imgTarget && bodyRef.current?.contains(imgTarget) && imgTarget.getAttribute('src')) {
      event.preventDefault();
      setLightbox(imgTarget.getAttribute('src'));
      return;
    }
    const target = (event.target as HTMLElement).closest<HTMLAnchorElement>('a[href]');
    if (!target || !bodyRef.current?.contains(target)) return;
    // 微信文章内链（含旧版相对链接）：桌面弹「即将打开公众号 X 的内容」确认
    // 窗；Android 退化到直接系统浏览器打开（决策⑨：微信风控让真机抓取与
    // 后台解析不可靠，不做对抗）。必须读原始属性而不是 target.href，相对
    // 链接会被 WebView 解析成应用 origin。
    const rawHref = target.getAttribute('href') ?? '';
    if (isWechatArticleHref(rawHref)) {
      event.preventDefault();
      if (isAndroidRuntime()) {
        void desktop.openExternal(wechatArticleHrefUrl(rawHref));
        return;
      }
      setWxLink(wechatArticleHrefUrl(rawHref));
      return;
    }
    if (!/^https?:\/\//i.test(target.href)) {
      event.preventDefault();
      return;
    }
    // 统一走应用内菜单：WebView 里直接跳转会污染阅读页，也拿不到复制入口。
    event.preventDefault();
    articleLinks.openFromEvent(event);
  };

  const copyQuote = async (quote: string) => {
    try {
      await navigator.clipboard.writeText(quote);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    } catch {
      // Clipboard access is best effort.
    }
  };

  const toStart = () => {
    const pane = paneRef.current;
    if (pane && pane.scrollTop > 0) {
      programmaticAt.current = performance.now();
      pane.scrollTop = 0;
    }
    positionRef.current = { percent: 0, anchor: null, interacted: true };
    setLivePercent(0);
    setBanner(null);
  };

  const leave = () => {
    flushProgress();
    model.closeArticle();
  };

  const busy = model.busy.has(detail.id);
  const [assignFolder,setAssignFolder]=React.useState(false);
  const shownPercent = state === 'read' ? 100 : livePercent;

  return (
    <section className="reader" aria-labelledby="reader-title">
      <header className="reader__bar">
        <button type="button" className="reader__back text-action" onClick={leave}>
          <Icon name="arrow" className="reader__back-icon" /> 返回列表
        </button>
        <div className="reader__heading">
          {/* 二级路径：回到收件箱的另一条路（返回列表按钮在左侧栏位）。 */}
          <SubViewHeader crumbs={[{ label: '收件箱', onClick: leave }, { label: detail.title }]} />
          <h1 id="reader-title" title={detail.title}>{detail.title}</h1>
          <p className="reader__meta">
            {detail.byline && <span className="reader__author">{detail.byline}</span>}
            {detail.site_name && detail.site_name !== detail.byline && (
              <>
                {detail.byline && <span aria-hidden="true">·</span>}
                <span title={detail.url}>{detail.site_name}</span>
              </>
            )}
            {!detail.byline && !detail.site_name && <span title={detail.url}>{hostOf(detail.url)}</span>}
            <span aria-hidden="true">·</span>
            <span>{detail.reading_minutes} 分钟</span>
            <span aria-hidden="true">·</span>
            <span>{state === 'read' ? '已读' : `已读 ${shownPercent}%`}</span>
          </p>
        </div>
        <div className="reader__actions">
          <div className="r6-reader-actions"><ArticleQuickActions id={detail.id} url={detail.url} text={detail.markdown || (detail.content_html ? new DOMParser().parseFromString(detail.content_html,'text/html').body.textContent || '' : '')} /><button title="添加到目录" aria-label="添加到目录" onClick={()=>setAssignFolder(true)}><FolderPlus/></button></div>
          {assignFolder&&<ShelfPicker id={detail.id} onClose={()=>setAssignFolder(false)}/>}
          {state === 'read' ? (
            <button type="button" className="text-action" disabled={busy} onClick={() => void model.setRead(detail.id, false)}>
              <Icon name="refresh" /> 标为未读
            </button>
          ) : (
            <button type="button" className="reader__done" disabled={busy} onClick={() => void model.setRead(detail.id, true)}>
              <Icon name="check" /> 标为已读
            </button>
          )}
        </div>
        <div className="reader__progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={shownPercent} aria-label="阅读进度">
          <span style={{ width: `${shownPercent}%` }} />
        </div>
      </header>

      <div className="reader__columns">
        <div className="reader-pane" ref={paneRef} tabIndex={-1}>
          {banner === 'resumed' && (
            <div className="reader-resume" role="status">
              <span>已回到上次读到的位置 · {detail.progress_percent}%</span>
              <button type="button" onClick={toStart}>从头开始</button>
              <button type="button" className="reader-resume__close" aria-label="关闭提示" onClick={() => setBanner(null)}>
                <Icon name="close" />
              </button>
            </div>
          )}
          <ReadingContextPanel detail={detail} onDetailChanged={model.applyDetail} />
          {detail.parse_status !== 'ok' && detail.parse_error && (
            <p className="reader-resume" role="status">{detail.parse_error}{detail.parse_status === 'failed' ? ' 链接已保留，可重新解析。' : ''}</p>
          )}
          <div
              className="reader-paper"
              ref={paperRef}
              onContextMenu={(event) => {
                // 长按（移动端 contextmenu）只阻止系统菜单：选区标注工具条由
                // annotator 流程弹出；另存为入口已收敛到列表卡右键。
                event.preventDefault();
              }}
            >
            {!detail.content_html.trim() && (
              <p className="reader-body" role={detail.parse_status === 'failed' ? 'alert' : 'status'}>
                {detail.parse_status === 'pending'
                  ? '正在解析文章正文，解析完成后会自动显示。'
                  : detail.parse_status === 'failed'
                    ? '正文解析失败，链接已保留。可重新解析或在浏览器打开。'
                    : '此文章没有可显示的正文。'}
              </p>
            )}
            <div className="reader-body" ref={bodyRef} data-testid="reader-body" onClick={handleArticleLink} />
            {lightbox && (
              <ImageLightbox src={lightbox} outsideClose={settings.lightboxOutsideClose} onClose={() => setLightbox(null)} />
            )}
            {pendingSelection && (
              <div className="reader-toolbar reader-toolbar--selection" role="toolbar" aria-label="标记操作" style={{ top: pendingSelection.top, left: pendingSelection.left }}>
                <button type="button" onClick={() => commitSelection(false)}><Icon name="highlighter" /> 标记</button>
                <button type="button" onClick={() => commitSelection(true)}><Icon name="capture" /> 标记并写笔记</button>
                <button type="button" onClick={() => void copyQuote(pendingSelection.quote)}>{copied ? '已复制' : '复制'}</button>
              </div>
            )}
            {toolbar && !pendingSelection && (
              <div className="reader-toolbar" role="toolbar" aria-label="标记操作" style={{ top: toolbar.top, left: toolbar.left }}>
                <button type="button" onClick={() => beginNote(toolbar.id)}><Icon name="capture" /> 写笔记</button>
                <button type="button" onClick={() => void copyQuote(toolbar.quote)}>{copied ? '已复制' : '复制'}</button>
                <button type="button" className="reader-toolbar__remove" onClick={() => removeAnnotation(toolbar.id)}><Icon name="trash" /> 取消标记</button>
              </div>
            )}
          </div>
        </div>

        <aside className={`reader-notes${sheetOpen ? ' is-open' : ''}`} id="reader-notes" aria-label="标记与笔记">
          <header className="reader-notes__header">
            <h2>标记与笔记 <span>{annotations.length} 条标记 · {noteCount} 条笔记</span></h2>
            {/* 只给窄列（抽屉形态）用：宽列里笔记常驻右侧，这个按钮不渲染。 */}
            {narrow && (
              <button type="button" className="reader-notes__close" aria-label="收起标记与笔记" onClick={() => setSheetOpen(false)}>
                <Icon name="close" />
              </button>
            )}
          </header>
          {annotations.length === 0 ? (
            <p className="reader-notes__empty">选中正文任意段落即可添加标记，再为标记写笔记。</p>
          ) : (
            <div className="reader-notes__list">
              {annotations.map((annotation) => (
                <NoteCard
                  key={annotation.id}
                  annotation={annotation}
                  selected={selectedId === annotation.id}
                  editing={editingId === annotation.id}
                  onSelect={() => focusAnnotation(annotation.id)}
                  onEdit={() => beginNote(annotation.id)}
                  onCancel={() => setEditingId(null)}
                  onSave={(note) => saveNote(annotation, note)}
                  onDelete={() => removeAnnotation(annotation.id)}
                />
              ))}
            </div>
          )}
          <p className="reader-notes__hint"><Icon name="highlighter" /> 选中正文任意段落即可添加标记</p>
        </aside>
      </div>
      {narrow && sheetOpen && <div className="reader-sheet-scrim" onClick={() => setSheetOpen(false)} aria-hidden="true" />}
      {/* 窄列的常驻入口：抽屉收起时，这是唯一能看见标记数的地方。 */}
      {narrow && (
        <button
          type="button"
          className={`reader-notes-toggle${sheetOpen ? ' is-open' : ''}`}
          aria-label={`标记与笔记，${annotations.length} 条标记 · ${noteCount} 条笔记`}
          aria-expanded={sheetOpen}
          aria-controls="reader-notes"
          onClick={() => setSheetOpen((open) => !open)}
        >
          <Icon name="highlighter" />
          <span>标记与笔记</span>
          <span className="reader-notes-toggle__count">{annotations.length}</span>
        </button>
      )}
      {articleLinks.node}
      {wxLink && <WechatLinkDialog url={wxLink} model={model} onClose={() => setWxLink(null)} />}
    </section>
  );
}
