/**
 * 阅读: the personal read-later library.
 *
 * Articles are fetched and stored by the Rust side (`todo_core::ReadingStore`)
 * under `~/.todo/reading/`; they belong to the user, not to any project. The
 * browser build has no such store, so the mock keeps a few sample articles in
 * memory for the e2e suite and `todo serve` reports the feature unavailable.
 *
 * Reading position follows Readeck / Karakeep: `progress_percent` for the
 * list, `progress_anchor` (the block the viewport was on) to restore the exact
 * place. 100% is read and sticky.
 */
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { isAndroidRuntime } from "./platform";
import type { AppSettings } from './appSettings';

export interface ReadingArticle {
  id: string;
  url: string;
  title: string;
  site_name: string;
  excerpt: string;
  byline: string | null;
  cover_path: string | null;
  word_count: number;
  reading_minutes: number;
  added_at: number;
  last_opened_at: number | null;
  progress_percent: number;
  progress_anchor: string | null;
  read_at: number | null;
  annotation_count: number;
  /** `pending` 时正文还在后台抓取；`failed` 时保留链接、可重试。 */
  parse_status: string;
  /** 上次解析失败的原因，成功时为空。 */
  parse_error: string;
  /** 统一收件箱：`article`（网页/本地文件）或 `note`（随记，note:// 伪 URL）。 */
  kind: ReadingKind;
  /** 随记最后编辑时间（epoch ms）；文章恒为 null。 */
  updated_at: number | null;
}

export type ReadingKind = 'article' | 'note';

export interface ReadingAnnotation {
  id: string;
  article_id: string;
  quote: string;
  start: number;
  end: number;
  note: string;
  created_at: number;
  updated_at: number;
}

export interface ReadingLink {
  reference: string;
  label: string;
  created_at: number;
}

export interface ReadingContext {
  saved_reason: string;
  focus_questions: string;
  revisit_condition: string;
  personal_notes: string;
  revisit_type: string;
  parse_status: string;
  project_links: ReadingLink[];
  task_links: ReadingLink[];
}

export interface ReadingContextInput {
  saved_reason: string;
  focus_questions: string;
  revisit_condition: string;
  personal_notes: string;
  revisit_type: string;
}

export interface ReadingArticleDetail extends ReadingArticle {
  content_html: string;
  markdown: string | null;
  image_dir: string;
  annotations: ReadingAnnotation[];
  context: ReadingContext;
}

/** 另存为的输出格式；与 Rust `ReadingExportFormat` 的小写 serde 命名一致。 */
export type ReadingExportFormat = 'html' | 'markdown';

/** 默认产品后缀：与 todo-core `ReadingExportNaming::default()` 保持一致。 */
export const READING_EXPORT_PRODUCT_SUFFIX = ' - Sumery Virgo';

/** 「另存为」包裹目录与文件名共用的前后缀（Rust 侧会再净化一遍）。 */
export interface ReadingExportNaming {
  prefix: string;
  suffix: string;
}

/** 从设置解析出命名前后缀（点击导出时取当前值）。 */
export function resolveExportNaming(settings: Pick<AppSettings, 'exportNaming' | 'exportPrefix' | 'exportSuffix'>): ReadingExportNaming {
  if (settings.exportNaming === 'plain') return { prefix: '', suffix: '' };
  if (settings.exportNaming === 'custom') return { prefix: settings.exportPrefix, suffix: settings.exportSuffix };
  return { prefix: '', suffix: READING_EXPORT_PRODUCT_SUFFIX };
}

export type ReadingNetworkRoute = 'auto' | 'proxy' | 'fallback' | 'direct';

export interface ReadingExportResult {
  /** 主文件（包裹目录里）的绝对路径。 */
  path: string;
  /** 包裹目录：正文文件与 `img/` 都在这里面。 */
  dir: string;
  /** 保存进 `img/` 的图片数量。 */
  images: number;
  network_warning?: string | null;
}

/** Android：`path` / `dir` 是展示路径（下载目录或 SAF 目录下的相对位置），
 * `uri` 是主文件的 content:// 地址，用来交给系统查看器打开。 */
export interface MobileExportResult extends ReadingExportResult {
  uri?: string;
  receipt_id?: string;
}

function emptyContext(): ReadingContext {
  return {
    saved_reason: '',
    focus_questions: '',
    revisit_condition: '',
    personal_notes: '',
    revisit_type: 'NONE',
    parse_status: 'ok',
    project_links: [],
    task_links: [],
  };
}

export interface AnnotationInput {
  id: string;
  article_id: string;
  quote: string;
  start: number;
  end: number;
  note: string;
}

export type ReadingFilter = 'all' | 'unread' | 'reading' | 'read';

export const READING_FILTER_LABEL: Record<ReadingFilter, string> = {
  all: '全部',
  unread: '未读',
  reading: '进行中',
  read: '已读',
};

export type ReadingState = 'unread' | 'reading' | 'read';

export function readingState(article: Pick<ReadingArticle, 'progress_percent' | 'read_at'>): ReadingState {
  if (article.read_at !== null || article.progress_percent >= 100) return 'read';
  if (article.progress_percent > 0) return 'reading';
  return 'unread';
}

export function filterArticles(articles: ReadingArticle[], filter: ReadingFilter): ReadingArticle[] {
  if (filter === 'all') return articles;
  return articles.filter((article) => readingState(article) === filter);
}

export function countByState(articles: ReadingArticle[]): Record<ReadingState, number> {
  const counts: Record<ReadingState, number> = { unread: 0, reading: 0, read: 0 };
  for (const article of articles) counts[readingState(article)] += 1;
  return counts;
}

/** Articles the sidebar badge counts: everything not yet finished. */
export function unfinishedCount(articles: ReadingArticle[]): number {
  return articles.filter((article) => readingState(article) !== 'read').length;
}

/**
 * The 继续阅读 banner appears for a real mid-article position: Karakeep's
 * 10–99% window, so a first glance does not nag and a finished read does not
 * offer to resume.
 */
export function shouldOfferResume(article: Pick<ReadingArticle, 'progress_percent' | 'read_at'>): boolean {
  return article.read_at === null && article.progress_percent >= 10 && article.progress_percent < 100;
}

export function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
}

/** Accepts what a user pastes: a bare host is promoted to https. */
export function normalizeInputUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  // 一次粘贴多行链接时，单行输入框会把换行折成空格；这种值必须拆开逐条入队，
  // 否则 `new URL` 会把空格编码进路径，拼出一个永远抓不到的地址。
  if (/\s/.test(trimmed)) return null;
  const candidate = /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
  try {
    const url = new URL(candidate);
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return null;
    if (!url.hostname.includes('.') && url.hostname !== 'localhost') return null;
    // 防御：路径里再出现 scheme，说明是两条链接被拼在了一起。
    if (/https?:\/\//i.test(url.pathname)) return null;
    return url.toString();
  } catch {
    return null;
  }
}

export type BatchScope = 'all' | 'wechat' | 'x';

export const BATCH_SCOPE_LABEL: Record<BatchScope, string> = {
  all: '全部类型',
  wechat: '微信文章',
  x: 'X（推特）',
};

function hostOf_(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return '';
  }
}

export function isWechatUrl(url: string): boolean {
  return hostOf_(url) === 'mp.weixin.qq.com';
}

/** 一条微信文章内链的解析结果：确认弹窗展示「即将打开公众号 X 的内容」。 */
export interface WechatLinkMeta {
  url: string;
  title: string | null;
  /** 公众号名（如 TonyBai）。 */
  nickname: string | null;
  author: string | null;
  /** `YYYY-MM-DD HH:MM`（北京时间）。 */
  publish_time: string | null;
}

/**
 * 「在 Virgo 打开」分享深链的载荷：Rust 已把链接秒回入列并后台解析，
 * 前端只负责切到收件箱并打开这篇。`id` 为空时带 error（入列失败）。
 */
export interface SharedOpenPayload {
  id: string | null;
  url: string;
  error: string | null;
}

export function isXStatusUrl(url: string): boolean {
  try {
    const host = hostOf_(url);
    return (
      (host === 'x.com' || host === 'twitter.com' || host === 'mobile.x.com' || host === 'mobile.twitter.com') &&
      /\/status(es)?\/\d+/.test(new URL(url).pathname)
    );
  } catch {
    return false;
  }
}

const URL_PATTERN = /https?:\/\/[^\s<>"'（）【】《》「」，。；：？！、]+/gi;
// Links pasted without a scheme, but only for the hosts we special-case.
const BARE_X_WECHAT_PATTERN =
  /(?:^|[\s（(<【「"',，;；])((?:x\.com|twitter\.com|mobile\.twitter\.com|mobile\.x\.com|mp\.weixin\.qq\.com)\/[^\s<>"'（）【】《》「」，。；：？！、]+)/gi;

function trimUrlEdge(url: string): string {
  return url.replace(/[)）\]】」』.,;；:：!！?？'""、，。]+$/u, '');
}

/**
 * Pulls every supported link out of free-form pasted text: anything the
 * extractor cannot parse stays behind, so users can paste whole notes or
 * chat logs. The scope narrows the result to one source type.
 */
export function extractBatchUrls(text: string, scope: BatchScope): string[] {
  const candidates = new Set<string>();
  for (const match of text.matchAll(URL_PATTERN)) candidates.add(trimUrlEdge(match[0]));
  for (const match of text.matchAll(BARE_X_WECHAT_PATTERN)) candidates.add(trimUrlEdge(match[1]));
  const urls: string[] = [];
  const seen = new Set<string>();
  for (const candidate of candidates) {
    const url = normalizeInputUrl(candidate);
    if (!url || seen.has(url)) continue;
    // A bare x.com profile page cannot be turned into an article; only
    // status links are parseable there.
    if (hostOf_(url) === 'x.com' || hostOf_(url) === 'twitter.com') {
      if (!isXStatusUrl(url)) continue;
    }
    const matchesScope =
      scope === 'all' || (scope === 'wechat' ? isWechatUrl(url) : isXStatusUrl(url));
    if (!matchesScope) continue;
    seen.add(url);
    urls.push(url);
  }
  return urls;
}

/**
 * Rewrites the stored `images/<file>` references to URLs the webview may
 * load. In the Tauri shell that is the asset protocol scoped to
 * `~/.todo/reading`; elsewhere the paths are left alone (mock content has none).
 */
export function resolveImageSources(contentHtml: string, imageDir: string): string {
  if (!isTauriRuntime()) return contentHtml;
  return contentHtml.replace(/src="images\/([^"]+)"/g, (_match, file: string) => {
    const path = `${imageDir}/${file}`;
    return `src="${convertFileSrc(path)}"`;
  });
}

export function coverSource(article: ReadingArticle): string | null {
  if (!article.cover_path) return null;
  if (!isTauriRuntime()) return article.cover_path.startsWith('http') ? article.cover_path : null;
  return convertFileSrc(article.cover_path);
}

// ── Anchors ──────────────────────────────────────────────────────────────────

/**
 * The anchor is the index of the first block whose bottom edge is below the
 * top of the scroll viewport: what the reader sees first. Blocks are numbered
 * in document order over the stored body, which never changes, so an index
 * points to the same paragraph next week.
 */
export const ANCHOR_ATTRIBUTE = 'data-r-idx';
const BLOCK_SELECTOR = 'p, h1, h2, h3, h4, h5, h6, li, blockquote, pre, figure, table, img, section > div';

export function numberBlocks(root: HTMLElement): HTMLElement[] {
  const blocks = Array.from(root.querySelectorAll<HTMLElement>(BLOCK_SELECTOR)).filter(
    (element) => !element.querySelector(BLOCK_SELECTOR) || element.tagName === 'LI' || element.tagName === 'FIGURE',
  );
  blocks.forEach((element, index) => element.setAttribute(ANCHOR_ATTRIBUTE, String(index)));
  return blocks;
}

export function anchorFromScroll(blocks: HTMLElement[], scroller: HTMLElement): string | null {
  const top = scroller.getBoundingClientRect().top;
  for (const block of blocks) {
    const rect = block.getBoundingClientRect();
    if (rect.bottom > top + 4) return `idx:${block.getAttribute(ANCHOR_ATTRIBUTE)}`;
  }
  return null;
}

export function parseAnchor(anchor: string | null | undefined): number | null {
  if (!anchor) return null;
  const match = /^idx:(\d+)$/.exec(anchor);
  return match ? Number(match[1]) : null;
}

/** Percentage read: how far the bottom of the viewport is into the content. */
export function percentFromScroll(scroller: HTMLElement): number {
  const total = scroller.scrollHeight;
  const visible = scroller.clientHeight;
  if (total <= visible + 2) return 100;
  const seen = scroller.scrollTop + visible;
  return Math.max(0, Math.min(100, Math.round((seen / total) * 100)));
}

// ── Transport ────────────────────────────────────────────────────────────────

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export class ReadingError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ReadingError';
  }
}

function asReadingError(value: unknown): ReadingError {
  if (value instanceof ReadingError) return value;
  if (value instanceof Error) return new ReadingError(value.message);
  if (typeof value === 'string') return new ReadingError(value);
  return new ReadingError('阅读库返回了未知错误');
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw asReadingError(error);
  }
}

// Mock library for the browser build: two articles so the list, the reader,
// the resume banner and annotations all have something to show.
const MOCK_BODY = `
<p>在信息过载的时代，我们每天都在接收大量的知识碎片。真正重要的，不是你读了多少，而是你是否有一套可持续的方法，将这些信息转化为自己的认知资产。</p>
<h2>一、从收集到结构化</h2>
<p>很多人把知识管理等同于「收藏」。但收藏只是开始，结构化才是关键。你需要为不同类型的内容找到合适的位置，让它们能够在未来被重新发现、重新组合。</p>
<p>知识的价值不在于拥有，而在于能够被激活和使用。一个可持续的知识系统，应该像花园一样，既有秩序，又能自然生长。</p>
<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAFklEQVR4nGP8z8DwnwEJmBRQRIReCAO4LgV2hLa5zwAAAABJRU5ErkJggg==" width="320" height="80" alt="示例图" />
<p>结构化的方法有很多，比如卡片笔记、PARA 方法、双向链接等。重要的是找到适合自己的方式，并坚持下去。不要追求完美的体系，先让它运转起来，再在实践中不断迭代。</p>
<h2>二、让知识服务于生活</h2>
<p>知识系统的最终目的是更好地生活，而不是成为另一个收藏的黑洞。你可以定期回顾自己的笔记，尝试将其中的想法应用到工作、学习或生活中。</p>
<p>当知识开始影响你的选择、改变你的行为时，它才真正成为了你的一部分。这也是持续建设知识系统的最大动力。</p>
<h2>三、小步快跑</h2>
<p>每天记录一条想法，每周整理一次，每月回顾一次。节奏比强度重要。</p>
<p>阅读的意义，不在于记住多少内容，而在于它能否改变你看待世界的方式。</p>
<p>延伸阅读：https://example.com/bare-link。也可以直接复制到别处。</p>
`;


const mockInk = new Map<string,string>();
const mockRich=new Map<string,string>();
const mockArticles: ReadingArticleDetail[] = [
  {
    id: 'rmock1',
    url: 'https://mp.weixin.qq.com/s/mock-knowledge-system',
    title: '如何建立一个可持续的个人知识系统',
    site_name: '长期主义者',
    excerpt: '不是收藏更多，而是让知识真正为你所用。构建属于自己的知识系统，是长期主义的起点。',
    byline: '长期主义者',
    cover_path: null,
    word_count: 420,
    reading_minutes: 2,
    added_at: Date.now() - 3 * 86_400_000,
    last_opened_at: Date.now() - 86_400_000,
    progress_percent: 42,
    progress_anchor: 'idx:4',
    read_at: null,
    annotation_count: 1,
    parse_status: 'ok',
    parse_error: '',
    kind: 'article',
    updated_at: null,
    content_html: MOCK_BODY,
    markdown: null,
    image_dir: '',
    annotations: [
      {
        id: 'amock1',
        article_id: 'rmock1',
        quote: '知识的价值不在于拥有，而在于能够被激活和使用。',
        start: 0,
        end: 0,
        note: '非常认同这句话。知识不是囤积，而是流动起来。',
        created_at: Date.now() - 86_400_000,
        updated_at: Date.now() - 86_400_000,
      },
    ],
    context: emptyContext(),
  },
  {
    id: 'rmock2',
    url: 'https://example.com/deep-work',
    title: '深度工作：在注意力稀缺的时代，如何掌控自己',
    site_name: 'example.com',
    excerpt: '深度工作不是一种技巧，而是一种生活方式。',
    byline: null,
    cover_path: null,
    word_count: 380,
    reading_minutes: 1,
    added_at: Date.now() - 7 * 86_400_000,
    last_opened_at: null,
    progress_percent: 0,
    progress_anchor: null,
    read_at: null,
    annotation_count: 0,
    parse_status: 'ok',
    parse_error: '',
    kind: 'article',
    updated_at: null,
    content_html: MOCK_BODY,
    markdown: null,
    image_dir: '',
    annotations: [],
    context: emptyContext(),
  },
];

// Mock annotation offsets are resolved against the rendered text on first
// load, since they are stored as the quote only.
function mockSummary(detail: ReadingArticleDetail): ReadingArticle {
  const { content_html: _html, markdown: _md, image_dir: _dir, annotations, ...rest } = detail;
  return { ...rest, annotation_count: annotations.length };
}

let mockNoteSequence = 1;

/** 浏览器 mock 的随记标题派生：与后端 derive_note_title 同口径（标题行优先）。 */
function mockNoteTitle(markdown: string): string {
  for (const line of markdown.split('\n')) {
    const trimmed = line.trim();
    if (trimmed.startsWith('#')) {
      const text = trimmed.replace(/^#+\s*/, '').trim();
      if (text) return text.slice(0, 60);
    }
  }
  const plain = mockNotePlainText(markdown);
  return plain ? plain.slice(0, 40) : '(随记)';
}

/** 摘要用的纯文本：跳过代码块/标题行，剥掉列表与任务记号。 */
function mockNotePlainText(markdown: string): string {
  const parts: string[] = [];
  let inFence = false;
  for (const raw of markdown.split('\n')) {
    const trimmed = raw.trim();
    if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) {
      inFence = !inFence;
      continue;
    }
    if (inFence || trimmed.startsWith('#') || trimmed.startsWith('---')) continue;
    const stripped = trimmed
      .replace(/^[-*>+]\s*/, '')
      .replace(/^\[ \]\s*/, '')
      .replace(/^\[x\]\s*/, '')
      .trim();
    if (stripped) parts.push(stripped);
  }
  return parts.join(' ');
}

/** 浏览器 mock 的极简渲染：段落化 + 转义；真渲染在后端 pulldown。 */
function mockNoteHtml(markdown: string): string {
  return markdown
    .split('\n\n')
    .map((block) => `<p>${block.replace(/[<>&]/g, (ch) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;' })[ch] ?? ch)}</p>`)
    .join('');
}

function mockFind(id: string): ReadingArticleDetail {
  const found = mockArticles.find((article) => article.id === id);
  if (!found) throw new ReadingError(`阅读记录不存在: ${id}`);
  return found;
}

let mockSequence = 3;
// Explicit opt-in only for the isolated browser review. Production and normal tests stay in-memory.
const previewKey='virgo-isolated-note-preview-v1';
const persistPreview=()=>{if(import.meta.env.VITE_ISOLATED_NOTE_PREVIEW==='1' && typeof localStorage!=='undefined')localStorage.setItem(previewKey,JSON.stringify({notes:mockArticles.filter(n=>n.kind==='note'),ink:[...mockInk],rich:[...mockRich],sequence:mockSequence,noteSequence:mockNoteSequence}));};
if(import.meta.env.VITE_ISOLATED_NOTE_PREVIEW==='1' && typeof localStorage!=='undefined'){
 try{const saved=JSON.parse(localStorage.getItem(previewKey)??'null');if(saved){mockArticles.unshift(...saved.notes);for(const [k,v] of saved.ink)mockInk.set(k,v);for(const [k,v] of saved.rich)mockRich.set(k,v);mockSequence=saved.sequence;mockNoteSequence=saved.noteSequence??(Math.max(0,...saved.notes.map((n:ReadingArticleDetail)=>Number(n.id.replace("rnote",""))||0))+1);}}catch{ /* do not overwrite invalid saved data on load */ }
}


/**
 * 抓图走哪条代理由 Rust 侧决定：已登录 Pro 设备时自动带上短期令牌
 * （令牌只在本机内存里，前端拿不到）。这里不再从前端设置里拼参数。
 */

export const reading = {
  /** Whether this build can hold a library at all. */
  available(): boolean {
    return isTauriRuntime() || !(typeof window !== 'undefined' && window.location.protocol.startsWith('http') && !window.location.hostname.includes('localhost'));
  },

  async list(): Promise<ReadingArticle[]> {
    if (isTauriRuntime()) return call<ReadingArticle[]>('reading_list');
    return mockArticles.map(mockSummary);
  },

  async importBrowserPage(url: string, html: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_import_browser', { url, html });
    return this.add(url);
  },

  /**
   * 解析微信文章内链的元数据（公众号名/标题/时间），给点击确认弹窗展示。
   * 只读不落库；浏览器 mock 没有跨域抓取能力，直接报错走弹窗的降级文案。
   */
  async resolveWechatLink(url: string): Promise<WechatLinkMeta> {
    if (isTauriRuntime()) return call<WechatLinkMeta>('reading_resolve_wechat_link', { url });
    throw new ReadingError('浏览器模式无法解析微信链接');
  },

  async add(url: string, route: ReadingNetworkRoute = 'auto'): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_add', { url, route });
    await new Promise((resolve) => window.setTimeout(resolve, 600));
    const existing = mockArticles.find((article) => article.url === url);
    if (existing) return existing;
    const detail: ReadingArticleDetail = {
      id: `rmock${mockSequence++}`,
      url,
      title: `示例文章 · ${hostOf(url)}`,
      site_name: hostOf(url),
      excerpt: '浏览器模式没有抓取能力，这是一篇占位文章。',
      byline: null,
      cover_path: null,
      word_count: 420,
      reading_minutes: 2,
      added_at: Date.now(),
      last_opened_at: null,
      progress_percent: 0,
      progress_anchor: null,
      read_at: null,
      annotation_count: 0,
      parse_status: 'ok',
      parse_error: '',
      kind: 'article',
      updated_at: null,
      content_html: MOCK_BODY,
      markdown: null,
      image_dir: '',
      annotations: [],
      context: emptyContext(),
    };
    mockArticles.unshift(detail);
    persistPreview();
    return detail;
  },

  /** 新增随记（统一收件箱 A′）：Markdown 直存，标题从正文派生。 */
  async noteAppend(markdown: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_note_append', { markdown });
    if (!markdown.trim()) throw new ReadingError('随记内容为空');
    if (new TextEncoder().encode(markdown).length > 24 * 1024 * 1024) throw new ReadingError('随记内容过大');
    const id = `rnote${mockNoteSequence++}`;
    const detail: ReadingArticleDetail = {
      id,
      url: `note://${id}`,
      title: mockNoteTitle(markdown),
      site_name: '',
      excerpt: mockNotePlainText(markdown).slice(0, 120),
      byline: null,
      cover_path: null,
      word_count: markdown.length,
      reading_minutes: Math.max(1, Math.ceil(markdown.length / 400)),
      added_at: Date.now(),
      last_opened_at: null,
      progress_percent: 0,
      progress_anchor: null,
      read_at: null,
      annotation_count: 0,
      parse_status: 'ok',
      parse_error: '',
      kind: 'note',
      updated_at: Date.now(),
      content_html: mockNoteHtml(markdown),
      markdown: markdown,
      image_dir: '',
      annotations: [],
      context: emptyContext(),
    };
    mockArticles.unshift(detail);
    persistPreview();
    return detail;
  },

  /** 编辑随记：整篇重渲染并刷新 updated_at（同步冲突裁决用）。 */
  async noteUpdate(id: string, markdown: string, expected?: string, revision?:import('./noteDraft').RichRevision): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_note_update', { id, markdown, expected,rich:revision?.rich,expectedRich:revision?.expectedRich });
    if((mockRich.get(id)??null)!==(revision?.expectedRich??null))throw new ReadingError('随记已被其他会话修改');
    const found = mockFind(id);
    if (found.kind !== 'note') throw new ReadingError('该条目不是随记');
    if (expected !== undefined && (found.markdown ?? '') !== expected) throw new ReadingError('随记已被其他会话修改，请复制当前文字并重新打开。');
    if (!markdown.trim()) throw new ReadingError('随记内容为空');
    if (new TextEncoder().encode(markdown).length > 24 * 1024 * 1024) throw new ReadingError('随记内容过大');
    found.title = mockNoteTitle(markdown);
    found.excerpt = mockNotePlainText(markdown).slice(0, 120);
    found.word_count = markdown.length;
    found.reading_minutes = Math.max(1, Math.ceil(markdown.length / 400));
    found.updated_at = Date.now();
    found.content_html = mockNoteHtml(markdown);
    found.markdown = markdown;
    if(revision)mockRich.set(id,revision.rich);
    persistPreview();
    return { ...found, annotations: [...found.annotations] };
  },

  async noteRich(id:string):Promise<string|null>{
    if(isTauriRuntime())return call<string|null>('reading_note_rich',{id});
    mockFind(id);return mockRich.get(id)??null;
  },
  /** Native note ink is local-only. Browser mocks are deliberately session-local. */
  async noteInk(id: string): Promise<string> {
    if (isTauriRuntime()) return call<string>('reading_note_ink', { id });
    const found = mockFind(id);
    if (found.kind !== 'note') throw new ReadingError('该条目不是随记');
    return mockInk.get(id) ?? '[]';
  },
  async noteInkUpdate(id: string, ink: string, expected: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_note_ink_update', { id, ink, expected });
    const found = mockFind(id);
    if (found.kind !== 'note' || (mockInk.get(id) ?? '[]') !== expected) throw new ReadingError('笔迹已被其他会话修改');
    mockInk.set(id, ink);persistPreview();
  },

  /** 打开本地文件导入：html/md → 文章，txt → 随记；同内容重复导入去重回跳。 */
  async importFile(path: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_import_file', { path });
    throw new ReadingError('浏览器模式没有本地文件读取能力，请在桌面应用中使用');
  },

  /** 毫秒级入列，正文在后台解析；连续添加不会被上一次抓取阻塞。 */
  async quickAdd(url: string, route: ReadingNetworkRoute = 'auto'): Promise<ReadingArticle> {
    if (isTauriRuntime()) return call<ReadingArticle>('reading_quick_add', { url, route });
    return mockSummary(await this.add(url, route));
  },

  async retryParse(id: string, route?: ReadingNetworkRoute): Promise<ReadingArticle> {
    if (isTauriRuntime()) return call<ReadingArticle>('reading_retry_parse', { id, route });
    const found = mockFind(id);
    found.parse_status = 'ok';
    return mockSummary(found);
  },

  /** 恢复被 App 重启打断的解析；返回重新入队的条数。 */
  async networkOnline(): Promise<boolean> {
    if (isAndroidRuntime()) {
      try {return (await call<boolean>('reading_network_online')) === true;}
      catch {return false;}
    }
    return navigator.onLine !== false;
  },
  async setParseEnabled(enabled: boolean): Promise<void> {
    if (isTauriRuntime()) await call<void>('reading_set_parse_enabled', {enabled});
  },
  async resumePending(): Promise<number> {
    if (isTauriRuntime()) return call<number>('reading_resume_pending');
    return 0;
  },

  /** 后台解析完成的通知；浏览器 mock 没有后台线程，返回空订阅。 */
  async onParsed(
    handler: (event: { id: string; status: string; error: string | null }) => void,
  ): Promise<() => void> {
    if (!isTauriRuntime()) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen<{ id: string; status: string; error: string | null }>('reading://parsed', (event) =>
      handler(event.payload),
    );
  },

  /**
   * 冷启动时分享深链事件可能先于前端监听器到达（Tauri 事件不缓存），
   * 挂载后先取一次 Rust 侧的待处理槽；热启动的后续分享走 onShareOpen。
   */
  async takeSharedOpen(): Promise<SharedOpenPayload | null> {
    if (isTauriRuntime()) return call<SharedOpenPayload | null>('reading_take_share_open');
    return null;
  },

  async onShareOpen(handler: (payload: SharedOpenPayload) => void): Promise<() => void> {
    if (!isTauriRuntime()) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen<SharedOpenPayload>('reading://share-open', (event) => handler(event.payload));
  },

  async get(id: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_get', { id });
    const found = mockFind(id);
    found.last_opened_at = Date.now();
    return { ...found, annotations: found.annotations.map((annotation) => ({ ...annotation })) };
  },

  async setProgress(id: string, percent: number, anchor: string | null): Promise<ReadingArticle> {
    if (isTauriRuntime()) return call<ReadingArticle>('reading_progress', { id, percent, anchor });
    const found = mockFind(id);
    if (found.read_at !== null && found.progress_percent === 100) return mockSummary(found);
    found.progress_percent = Math.min(100, percent);
    found.progress_anchor = percent === 0 || percent >= 100 ? null : anchor;
    found.read_at = percent >= 100 ? Date.now() : null;
    return mockSummary(found);
  },

  async setRead(id: string, read: boolean): Promise<ReadingArticle> {
    if (isTauriRuntime()) return call<ReadingArticle>('reading_set_read', { id, read });
    const found = mockFind(id);
    if (read) {
      found.progress_percent = 100;
      found.progress_anchor = null;
      found.read_at = Date.now();
    } else {
      found.read_at = null;
      if (found.progress_percent === 100) found.progress_percent = 0;
    }
    return mockSummary(found);
  },

  async updateContext(id: string, input: ReadingContextInput): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_update_context', { id, context: input });
    const found = mockFind(id);
    found.context = { ...found.context, ...input, revisit_type: input.revisit_type || 'NONE' };
    return found;
  },

  /** Re-fetch: only source metadata/body change; context is untouched. */
  async refetch(id: string, route?: ReadingNetworkRoute): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_refetch', { id, route });
    const found = mockFind(id);
    found.title = `${found.title}（已重新解析）`;
    found.context.parse_status = 'ok';
    return found;
  },

  /** 按需展开 X（推特）串文：多拉一次 /2/thread，把后续推文并进正文。 */
  async expandThread(id: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_expand_thread', { id });
    const found = mockFind(id);
    found.context.parse_status = 'ok';
    return found;
  },

  async linkProject(id: string, projectRef: string, label: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_link_project', { id, projectRef, label });
    const found = mockFind(id);
    if (!found.context.project_links.some((link) => link.reference === projectRef)) {
      found.context.project_links.push({ reference: projectRef, label, created_at: Date.now() });
    }
    return found;
  },

  async unlinkProject(id: string, projectRef: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_unlink_project', { id, projectRef });
    const found = mockFind(id);
    found.context.project_links = found.context.project_links.filter((link) => link.reference !== projectRef);
    return found;
  },

  async linkTask(id: string, taskRef: string, label: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_link_task', { id, taskRef, label });
    const found = mockFind(id);
    if (!found.context.task_links.some((link) => link.reference === taskRef)) {
      found.context.task_links.push({ reference: taskRef, label, created_at: Date.now() });
    }
    return found;
  },

  async unlinkTask(id: string, taskRef: string): Promise<ReadingArticleDetail> {
    if (isTauriRuntime()) return call<ReadingArticleDetail>('reading_unlink_task', { id, taskRef });
    const found = mockFind(id);
    found.context.task_links = found.context.task_links.filter((link) => link.reference !== taskRef);
    return found;
  },

  /** Markdown 引用卡片. The mock mirrors the Rust layout. */
  async exportReference(id: string): Promise<string> {
    if (isTauriRuntime()) return call<string>('reading_export_reference', { id });
    const found = mockFind(id);
    const context = found.context;
    return [
      '---', 'type: reading', `title: ${found.title}`, `url: ${found.url}`,
      `captured_at: ${found.added_at}`, '---', '', `# ${found.title}`, '',
      '# 收藏原因', '', context.saved_reason || '（未填写）', '',
      '# 未来关注点', '', context.focus_questions || '（未填写）', '',
      '# 阅读笔记', '', context.personal_notes || '（未填写）', '',
      ...context.project_links.map((link) => `- ${link.reference}${link.label ? `（${link.label}）` : ''}`),
      ...context.task_links.map((link) => `- ${link.reference}`),
    ].join('\n');
  },

  async remove(id: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_remove', { id });
    const index = mockArticles.findIndex((article) => article.id === id);
    if (index >= 0) mockArticles.splice(index, 1);
    mockInk.delete(id);mockRich.delete(id);persistPreview();
  },

  /** 另存为 HTML / Markdown：在所选目录下建包裹目录（正文 + img/），命名用前后缀。 */
  async exportArticle(id: string, format: ReadingExportFormat, dir: string, naming: ReadingExportNaming, route: ReadingNetworkRoute = 'auto'): Promise<ReadingExportResult> {
    if (isTauriRuntime()) {
      return call<ReadingExportResult>('reading_export_article', { id, format, dir, prefix: naming.prefix, suffix: naming.suffix, route });
    }
    const found = mockFind(id);
    const name = `${naming.prefix}${found.title}${naming.suffix}`;
    return { path: `${dir}/${name}.${format === 'html' ? 'html' : 'md'}`, dir: `${dir}/${name}`, images: 0 };
  },

  /** Android 专用：先由原生弹窗选「下载目录 / 其他目录」，再发布暂存产物。 */
  async exportArticleMobile(id: string, format: ReadingExportFormat, naming: ReadingExportNaming, destination: 'downloads' | 'tree', route: ReadingNetworkRoute = 'auto'): Promise<MobileExportResult> {
    if (isTauriRuntime()) {
      return call<MobileExportResult>('reading_export_article_mobile', { id, format, destination, prefix: naming.prefix, suffix: naming.suffix, route });
    }
    throw new Error('浏览器版不支持另存到手机目录，请使用桌面端或 Android 应用。');
  },

  /** Android native clipboard: copy the saved relative location plus the recorded content URI. */
  async copySavedLocation(path: string, uri: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_copy_saved_location', { path, uri });
    throw new Error('请使用 Android 应用复制保存位置。');
  },

  /** The native receipt, not a renderer-provided file list, bounds the ZIP. */
  async shareSavedArticle(id: string, receiptId: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_share_saved_article', { id, receiptId });
    throw new Error('请使用 Android 应用分享完整文章包。');
  },

  /** Android：用 content:// 地址交给系统查看器打开导出的正文。 */
  async openSavedUri(uri: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_open_exported_mobile', { uri });
    throw new Error('浏览器版无法打开本机文件，请使用桌面端。');
  },

  /** 用系统默认应用打开刚导出的文件；Rust 侧只放行已存在的 .html / .md。 */
  async openSavedFile(path: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('open_exported_file', { path });
    throw new Error('浏览器版无法打开本机文件，请使用桌面端。');
  },

  /** 在访达 / 资源管理器中打开导出的包裹目录；Rust 侧只放行已存在的目录。 */
  async openSavedDir(path: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('open_exported_dir', { path });
    throw new Error('浏览器版无法打开本机目录，请使用桌面端。');
  },

  async upsertAnnotation(annotation: AnnotationInput): Promise<ReadingAnnotation> {
    if (isTauriRuntime()) return call<ReadingAnnotation>('reading_annotation_upsert', { annotation });
    const found = mockFind(annotation.article_id);
    const now = Date.now();
    const existing = found.annotations.find((item) => item.id === annotation.id);
    if (existing) {
      Object.assign(existing, { quote: annotation.quote, start: annotation.start, end: annotation.end, note: annotation.note, updated_at: now });
      return { ...existing };
    }
    const created: ReadingAnnotation = { ...annotation, created_at: now, updated_at: now };
    found.annotations.push(created);
    return { ...created };
  },

  async deleteAnnotation(articleId: string, id: string): Promise<void> {
    if (isTauriRuntime()) return call<void>('reading_annotation_delete', { id });
    const found = mockFind(articleId);
    found.annotations = found.annotations.filter((item) => item.id !== id);
  },
};
