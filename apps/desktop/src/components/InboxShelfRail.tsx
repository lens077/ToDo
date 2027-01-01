import * as React from 'react';
import { Icon } from './Icon';
import type { Shelf } from '../lib/inboxLibrary';
interface Props {
  items: Shelf[];
  active: string;
  min: number;
  max: number;
  select: (id: string) => void;
  create: () => void;
}
export function InboxShelfRail({
  items,
  active,
  min,
  max,
  select,
  create,
}: Props) {
  const ref = React.useRef<HTMLDivElement>(null),
    meter = React.useRef<HTMLDivElement>(null),
    [visible, setVisible] = React.useState(items.length),
    [open, setOpen] = React.useState(false);
  React.useLayoutEffect(() => {
    const node = ref.current,
      m = meter.current;
    if (!node || !m) return;
    const fit = () => {
      const sizes = Array.from(
        m.children,
        (x) => (x as HTMLElement).offsetWidth,
      );
      const width = node.clientWidth,
        gap = 4,
        moreWidth = sizes.at(-1) ?? 44;
      function fits(n: number, hasMore: boolean) {
        let line = 1,
          used = 0;
        for (const w of [
          ...sizes.slice(0, 2 + n),
          ...(hasMore ? [moreWidth] : []),
        ]) {
          if (used && used + gap + w > width) {
            line++;
            used = 0;
          }
          used += (used ? gap : 0) + Math.min(w, width);
        }
        return line <= max;
      }
      let n = items.length;
      if (!fits(n, false)) {
        while (n > 0 && !fits(n, true)) n--;
      }
      setVisible(n);
    };
    const observer = new ResizeObserver(fit);
    observer.observe(node);
    observer.observe(m);
    fit();
    return () => observer.disconnect();
  }, [items, max]);
  React.useEffect(() => {
    if (!open) return;
    const close = (e: PointerEvent) => {
      if (!(e.target as Element)?.closest('.r6-folder-overflow'))
        setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', key);
    };
  }, [open]);
  const chip = (s: Shelf, measure = false) => (
    <button
      key={s.id}
      className={s.id === active ? 'selected' : ''}
      tabIndex={measure ? -1 : undefined}
      onClick={() => {
        select(s.id);
        setOpen(false);
      }}
    >
      <Icon name="folder" />
      {s.label}
      <small>{s.articles.length}</small>
    </button>
  );
  return (
    <div className="r6-shelf-wrap">
      <div className="r6-shelf-meter" ref={meter} aria-hidden="true" inert>
        <button>全部</button>
        <button>
          <Icon name="plus" />
        </button>
        {items.map((s) => chip(s, true))}
        <button>
          <Icon name="folder" />+{items.length}
        </button>
      </div>
      <div
        ref={ref}
        className="r6-shelves"
        style={{ minHeight: Math.max(44, min * 48 - 4) }}
        aria-label="分类目录"
      >
        <button
          className={!active ? 'selected' : ''}
          onClick={() => select('')}
        >
          全部
        </button>
        <button aria-label="创建目录" title="创建目录" onClick={create}>
          <Icon name="plus" />
        </button>
        {items.slice(0, visible).map((s) => chip(s))}
        {visible < items.length && (
          <div className="r6-folder-overflow">
            <button
              className={
                items.slice(visible).some((s) => s.id === active)
                  ? 'selected'
                  : ''
              }
              aria-label={'其余 ' + (items.length - visible) + ' 个目录'}
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              <Icon name="folder" />+{items.length - visible}
            </button>
            {open && (
              <div className="r6-pop">
                {items.slice(visible).map((s) => chip(s))}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
