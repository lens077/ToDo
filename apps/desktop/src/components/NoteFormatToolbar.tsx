import * as React from 'react';
import { createPortal } from 'react-dom';
import { Icon } from './Icon';
import { noteTools, readNoteToolPlans, writeNoteToolPlans, type NoteToolId, type NoteToolPlans } from '../lib/noteToolPlans';
import './NoteFormatToolbar.css';
import { NoteToolGlyph } from './NoteToolGlyph';
import { NoteToolPlanSettings } from './NoteToolPlanSettings';

const metadata = new Map(noteTools.map(tool => [tool.id, tool]));
export interface NoteFormatToolbarProps {
  onAction: (id: NoteToolId) => void;
  disabled?: boolean;
  activeIds?: readonly NoteToolId[];
  /** Actions not implemented by the editor are unavailable, never presented as functional. */
  supportedIds?: readonly NoteToolId[];
  orientation?: 'auto' | 'vertical' | 'horizontal';
  className?: string;
}

export function NoteFormatToolbar({ onAction, disabled = false, activeIds = [], supportedIds = [], orientation = 'auto', className = '' }: NoteFormatToolbarProps) {
  const [store, setStore] = React.useState(readNoteToolPlans);
  const [more, setMore] = React.useState(false);
  const [settings, setSettings] = React.useState(false);
  const [position, setPosition] = React.useState<React.CSSProperties>({ left: 0, top: 0 });
  const [capacity, setCapacity] = React.useState(5);
  const [vertical, setVertical] = React.useState(orientation === 'vertical');
  const root = React.useRef<HTMLDivElement>(null);
  const moreButton = React.useRef<HTMLButtonElement>(null);
  const previousFocus = React.useRef<HTMLElement | null>(null);
  const supported = React.useMemo(() => new Set(supportedIds), [supportedIds]);
  const current = store.plans.find(p => p.id === (store.currentId ?? store.defaultId)) ?? store.plans.find(p => p.id === store.defaultId)!;
  const enabled = current.order.filter(id => current.enabled.includes(id) && supported.has(id));
  const visible = enabled.slice(0, capacity);
  const overflow = enabled.slice(capacity);

  React.useLayoutEffect(() => {
    if (!root.current) return;
    const el = root.current;
    const recalc = () => {
      const rect = el.getBoundingClientRect();
      const isVertical = orientation === 'vertical' || (orientation === 'auto' && rect.width < 85);
      setVertical(isVertical);
      const size = isVertical ? Math.max(0, Math.min(rect.height, window.innerHeight - rect.top - 8)) : rect.width;
      const style = getComputedStyle(el);
      const gap=parseFloat(style.gap)||0;
      const unit=parseFloat(style.getPropertyValue('--note-tool-size'))||32;
      const padding=isVertical?parseFloat(style.paddingTop)+parseFloat(style.paddingBottom)+parseFloat(style.borderTopWidth)+parseFloat(style.borderBottomWidth):parseFloat(style.paddingLeft)+parseFloat(style.paddingRight)+parseFloat(style.borderLeftWidth)+parseFloat(style.borderRightWidth);
      setCapacity(Math.max(0,Math.floor((size-padding+gap+.01)/(unit+gap))-1));
    };
    const observer = new ResizeObserver(recalc);
    observer.observe(el);
    window.addEventListener('resize', recalc);
    recalc();
    return () => { observer.disconnect(); window.removeEventListener('resize', recalc); };
  }, [orientation]);
  React.useEffect(() => {
    if (!more) return;
    const close = (e: KeyboardEvent) => { if (e.key === 'Escape') { setMore(false); moreButton.current?.focus(); } };
    const outside = (e: MouseEvent) => { const target = e.target as HTMLElement; if (!root.current?.contains(target) && !target.closest('.note-format-popover')) setMore(false); };
    const reposition = () => setMore(false);
    window.addEventListener('keydown', close); window.addEventListener('pointerdown', outside); window.addEventListener('resize', reposition);
    return () => { window.removeEventListener('keydown', close); window.removeEventListener('pointerdown', outside); window.removeEventListener('resize', reposition); };
  }, [more]);
  const update = (next: NoteToolPlans): boolean => {
    try { writeNoteToolPlans(next); setStore(next); return true; } catch { return false; }
  };
  const run = (id: NoteToolId) => { setMore(false); if (!disabled) onAction(id); };
  const openMore = () => {
    const rect = moreButton.current?.getBoundingClientRect();
    if (!rect) return;
    const width = Math.min(260, window.innerWidth - 16);
    const height = Math.min(420, Math.max(100, window.innerHeight - 16));
    const ime = document.documentElement.hasAttribute('data-note-ime'), vv = window.visualViewport;
    const imeBottom = (vv?.offsetTop ?? 0) + (vv?.height ?? innerHeight);
    setPosition({ left: Math.max(8, Math.min(vertical ? rect.right + 6 : rect.right - width, window.innerWidth - width - 8)), ...(ime ? {top:rect.bottom+5,maxHeight:Math.max(96,Math.min(height,imeBottom-rect.bottom-13))} : {top:Math.max(8,Math.min(rect.bottom+5,window.innerHeight-height-8))}) });
    setMore(v => !v);
  };
  const actionButton = (id: NoteToolId, menu = false) => {
    const tool = metadata.get(id)!;
    return <button type="button" key={id} className={menu ? 'note-format-menu-item' : 'note-format-button'} title={tool.label} aria-label={tool.label} aria-pressed={activeIds.includes(id)} disabled={disabled} onPointerDown={e => e.preventDefault()} onMouseDown={e => e.preventDefault()} onClick={() => run(id)}>
      <span className="note-format-glyph" aria-hidden="true"><NoteToolGlyph glyph={tool.glyph}/></span>{menu && <span>{tool.label}</span>}
    </button>;
  };
  function openSettings() { previousFocus.current = moreButton.current; setMore(false); setSettings(true); }
  function closeSettings(){setSettings(false);requestAnimationFrame(()=>previousFocus.current?.focus());}
  return <div className={`note-format-toolbar ${vertical ? 'vertical' : 'horizontal'} ${className}`} ref={root} role="toolbar" aria-label="文字格式" aria-orientation={vertical ? 'vertical' : 'horizontal'}>
    {visible.map(id => actionButton(id))}
    <button className="note-format-button note-format-more" type="button" ref={moreButton} title="更多格式" aria-label="更多格式" aria-expanded={more} onPointerDown={e => e.preventDefault()} onMouseDown={e => e.preventDefault()} onClick={openMore}><Icon name="more"/></button>
    {more && createPortal(<div className="note-format-popover" style={position} role="group" aria-label="更多格式">
      {overflow.length>0&&<><div className="note-format-menu-label">当前方案 · 更多</div>{overflow.map(id => actionButton(id, true))}</>}
      <div className="note-format-menu-label">其他功能</div>{current.order.filter(id => !current.enabled.includes(id) && supported.has(id)).map(id => actionButton(id, true))}
      <button type="button" className="note-format-menu-item" onPointerDown={e => e.preventDefault()} onMouseDown={e => e.preventDefault()} onClick={openSettings}><Icon name="settings" />编辑工具方案</button>
    </div>, document.body)}
    {settings && createPortal(<NoteToolPlanSettings store={store} current={current} supported={supported} onUpdate={update} onClose={closeSettings}/>, document.body)}
  </div>;
}
