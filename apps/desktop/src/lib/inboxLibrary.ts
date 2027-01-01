import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime } from './platform';
import type { ReadingArticle } from './reading';
import { readingState } from './reading';

export interface Shelf {
  id: string;
  label: string;
  articles: string[];
}
export interface LibraryPreferences {
  layout: 'grid' | 'list';
  density: 'comfortable' | 'compact';
  order: 'new' | 'old' | 'title' | 'progress';
  grouped: boolean;
  rows: number;
  minRows: number;
}
export const defaults: LibraryPreferences = {
  layout: 'list',
  density: 'comfortable',
  order: 'new',
  grouped: true,
  rows: 1,
  minRows: 1,
};
const key = 'virgo.reading.collections.v1',
  pref = 'virgo.reading.library-view.v1';
type ShelfOp =
  | { kind: 'create'; id: string; label: string; article?: string }
  | { kind: 'assign'; id: string; article: string; selected: boolean };
let memory: Shelf[] = [];
let initializing: Promise<void> | undefined;
function legacyShelves(): Shelf[] {
  const raw: unknown = JSON.parse(localStorage.getItem(key) || '[]');
  if (
    !Array.isArray(raw) ||
    !raw.every(
      (s) =>
        typeof s?.id === 'string' &&
        typeof s.label === 'string' &&
        Array.isArray(s.articles) &&
        s.articles.every((a: unknown) => typeof a === 'string'),
    )
  )
    throw new Error('旧目录格式异常，未删除原记录');
  return raw;
}
function publish(next: Shelf[]) {
  memory = next;
  window.dispatchEvent(new Event('virgo:shelves'));
  return next;
}
export function shelves(): Shelf[] {
  if (isTauriRuntime()) return memory;
  try {
    return legacyShelves();
  } catch {
    return [];
  }
}
export async function refreshShelves() {
  if (!isTauriRuntime()) return;
  if (!initializing)
    initializing = (async () => {
      const legacy = localStorage.getItem(key);
      const change =
        legacy === null
          ? { kind: 'load' }
          : { kind: 'import', legacy: legacyShelves() };
      const data = await invoke<Shelf[]>('reading_change_shelves', { change });
      if (legacy !== null) localStorage.removeItem(key);
      publish(data);
    })().finally(() => {
      initializing = undefined;
    });
  await initializing;
}
export async function changeShelf(change: ShelfOp) {
  if (isTauriRuntime()) {
    await refreshShelves();
    return publish(await invoke<Shelf[]>('reading_change_shelves', { change }));
  }
  const current = shelves();
  const next =
    change.kind === 'create'
      ? [
          ...current,
          {
            id: change.id,
            label: change.label,
            articles: change.article ? [change.article] : [],
          },
        ]
      : current.map((s) =>
          s.id !== change.id
            ? s
            : {
                ...s,
                articles: change.selected
                  ? [...new Set([...s.articles, change.article])]
                  : s.articles.filter((a) => a !== change.article),
              },
        );
  localStorage.setItem(key, JSON.stringify(next));
  return publish(next);
}
export async function articleRemovedFromShelves(id: string) {
  if (isTauriRuntime()) {
    await refreshShelves();
    return;
  } // native FK cascade
  const next = shelves().map((s) => ({
    ...s,
    articles: s.articles.filter((a) => a !== id),
  }));
  localStorage.setItem(key, JSON.stringify(next));
  publish(next);
}
export function preferences(): LibraryPreferences {
  try {
    return { ...defaults, ...JSON.parse(localStorage.getItem(pref) || '{}') };
  } catch {
    return defaults;
  }
}
export function savePreferences(p: LibraryPreferences) {
  localStorage.setItem(pref, JSON.stringify(p));
  window.dispatchEvent(new Event('virgo:library-view'));
}
export function localDay(date: number) {
  const x = new Date(date);
  return [
    x.getFullYear(),
    String(x.getMonth() + 1).padStart(2, '0'),
    String(x.getDate()).padStart(2, '0'),
  ].join('-');
}
export function visibleArticles(
  rows: ReadingArticle[],
  shelf: Shelf | undefined,
  state: string,
  query: string,
  start: string,
  end: string,
  order: LibraryPreferences['order'],
) {
  const q = query.trim().toLocaleLowerCase(),
    ids = shelf ? new Set(shelf.articles) : null;
  return rows
    .filter(
      (a) =>
        a.kind === 'article' &&
        (!ids || ids.has(a.id)) &&
        (!q ||
          [a.title, a.url, a.site_name, a.excerpt].some((s) =>
            s?.toLocaleLowerCase().includes(q),
          )) &&
        (!start || localDay(a.added_at) >= start) &&
        (!end || localDay(a.added_at) <= end) &&
        (state === 'all' ||
          (state === 'pending'
            ? ['failed', 'pending'].includes(a.parse_status)
            : !['failed', 'pending'].includes(a.parse_status) &&
              readingState(a) === state)),
    )
    .sort((a, b) =>
      order === 'title'
        ? a.title.localeCompare(b.title, 'zh-CN')
        : order === 'progress'
          ? b.progress_percent - a.progress_percent
          : order === 'old'
            ? a.added_at - b.added_at
            : b.added_at - a.added_at,
    );
}
