import * as React from 'react';
import { createPortal } from 'react-dom';
import { Icon } from './Icon';
import { moveNoteTool, noteTools, readNoteToolPlans, removeNoteToolPlan, writeNoteToolPlans, type NoteToolId, type NoteToolPlans, type NoteToolPlan } from '../lib/noteToolPlans';
import './NoteFormatToolbar.css';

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

export function NoteFormatToolbar({ onAction, disabled = false, activeIds = [], supportedIds = noteTools.map(t => t.id), orientation = 'auto', className = '' }: NoteFormatToolbarProps) {
  const [store, setStore] = React.useState(readNoteToolPlans);
  const [currentId, setCurrentId] = React.useState(store.currentId ?? store.defaultId);
  const [more, setMore] = React.useState(false);
  const [settings, setSettings] = React.useState(false);
  const [position, setPosition] = React.useState<React.CSSProperties>({ left: 0, top: 0 });
  const [capacity, setCapacity] = React.useState(5);
  const [vertical, setVertical] = React.useState(orientation === 'vertical');
  const [error, setError] = React.useState('');
  const root = React.useRef<HTMLDivElement>(null);
  const moreButton = React.useRef<HTMLButtonElement>(null);
  const previousFocus = React.useRef<HTMLElement | null>(null);
  const settingsDialog = React.useRef<HTMLDialogElement>(null);
  const orderList = React.useRef<HTMLDivElement>(null);
  const drag = React.useRef<{
    pointer: number; id: NoteToolId; from: number; target: number; startY: number; y: number; scroll: number;
    rows: HTMLElement[]; rects: DOMRect[]; frame: number;
  } | null>(null);
  const supported = React.useMemo(() => new Set(supportedIds), [supportedIds]);
  const current = store.plans.find(p => p.id === currentId) ?? store.plans.find(p => p.id === store.defaultId)!;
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
      const step = (parseFloat(style.getPropertyValue('--note-tool-size')) || 32) + (parseFloat(style.gap) || 0);
      setCapacity(Math.max(0, Math.floor((size - 8 + (parseFloat(style.gap) || 0)) / step) - 1));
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
  React.useEffect(() => {
    if (!settings) return;
    const dialog = settingsDialog.current;
    dialog?.showModal();
    return () => { const d = drag.current; if (d) { if (d.frame) cancelAnimationFrame(d.frame); d.rows.forEach(row => { row.style.transform = ''; row.classList.remove('dragging'); }); drag.current = null; } if (dialog?.open) dialog.close(); previousFocus.current?.focus(); };
  }, [settings]);
  const update = (next: NoteToolPlans) => {
    try { writeNoteToolPlans(next); setStore(next); setError(''); } catch { setError('无法保存，请检查存储空间。'); }
  };
  const edit = (patch: Partial<NoteToolPlan>) => update({ ...store, plans: store.plans.map(p => p.id === current.id ? { ...p, ...patch } : p) });
  const create = (copy: boolean) => {
    const id = globalThis.crypto?.randomUUID?.() ?? `plan-${Date.now()}`;
    const name = copy ? `${current.name} 副本` : '新方案';
    const next = { ...store, currentId: id, plans: [...store.plans, { ...current, id, name, enabled: copy ? [...current.enabled] : [] }] };
    update(next); setCurrentId(id);
  };
  const remove = () => {
    if (store.plans.length <= 1) return;
    const next = removeNoteToolPlan(store, current.id);
    update({ ...next, currentId: next.defaultId }); setCurrentId(next.defaultId);
  };
  const run = (id: NoteToolId) => { setMore(false); if (!disabled) onAction(id); };
  const paintDrag = () => {
    const d = drag.current, list = orderList.current;
    if (!d || !list) return;
    const bounds = list.getBoundingClientRect();
    const edge = 30, velocity = d.y < bounds.top + edge ? -Math.min(14, Math.ceil((bounds.top + edge - d.y) / 3)) : d.y > bounds.bottom - edge ? Math.min(14, Math.ceil((d.y - bounds.bottom + edge) / 3)) : 0;
    if (velocity) list.scrollTop += velocity;
    const delta = d.y - d.startY + list.scrollTop - d.scroll;
    const center = d.rects[d.from].top + d.rects[d.from].height / 2 + delta;
    let target = d.from;
    for (let i = 0; i < d.rects.length; i++) {
      const midpoint = d.rects[i].top + d.rects[i].height / 2;
      if (i > d.from && center > midpoint) target = i;
      if (i < d.from && center < midpoint) { target = i; break; }
    }
    d.target = target;
    d.rows.forEach((row, i) => {
      let shift = 0;
      if (i === d.from) shift = delta;
      else if (i > d.from && i <= target) shift = d.rects[i - 1].top - d.rects[i].top;
      else if (i < d.from && i >= target) shift = d.rects[i + 1].top - d.rects[i].top;
      row.style.transform = shift ? `translate3d(0,${shift}px,0)` : '';
    });
    d.frame = velocity ? requestAnimationFrame(paintDrag) : 0;
  };
  const startDrag = (e: React.PointerEvent<HTMLButtonElement>, id: NoteToolId, from: number) => {
    if (e.button !== 0 || !orderList.current) return;
    e.preventDefault();
    const rows = Array.from(orderList.current.querySelectorAll<HTMLElement>('.note-format-order-row'));
    drag.current = { pointer: e.pointerId, id, from, target: from, startY: e.clientY, y: e.clientY, scroll: orderList.current.scrollTop, rows, rects: rows.map(row => row.getBoundingClientRect()), frame: 0 };
    rows[from].classList.add('dragging');
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const dragMove = (e: React.PointerEvent<HTMLButtonElement>) => {
    const d = drag.current;
    if (!d || d.pointer !== e.pointerId) return;
    d.y = e.clientY;
    if (!d.frame) d.frame = requestAnimationFrame(paintDrag);
  };
  const finishDrag = (e: React.PointerEvent<HTMLButtonElement>, cancel = false) => {
    const d = drag.current;
    if (!d || d.pointer !== e.pointerId) return;
    if (d.frame) cancelAnimationFrame(d.frame);
    d.frame = 0;
    if (!cancel) { d.y = e.clientY; paintDrag(); if (d.frame) cancelAnimationFrame(d.frame); }
    d.rows.forEach(row => { row.style.transform = ''; row.classList.remove('dragging'); });
    drag.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    if (!cancel && d.from !== d.target) edit({ order: moveNoteTool(current.order, d.id, d.target) });
  };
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
      <span aria-hidden="true">{tool.glyph}</span>{menu && <span>{tool.label}</span>}
    </button>;
  };
  function openSettings() { previousFocus.current = document.activeElement as HTMLElement; setMore(false); setSettings(true); }
  return <div className={`note-format-toolbar ${vertical ? 'vertical' : 'horizontal'} ${className}`} ref={root} role="toolbar" aria-label="文字格式" aria-orientation={vertical ? 'vertical' : 'horizontal'}>
    {visible.map(id => actionButton(id))}
    <button className="note-format-button note-format-more" type="button" ref={moreButton} title="更多格式" aria-label="更多格式" aria-expanded={more} onPointerDown={e => e.preventDefault()} onMouseDown={e => e.preventDefault()} onClick={openMore}>···</button>
    {more && createPortal(<div className="note-format-popover" style={position} role="group" aria-label="更多格式">
      {overflow.map(id => actionButton(id, true))}
      {current.order.filter(id => !current.enabled.includes(id) && supported.has(id)).map(id => actionButton(id, true))}
      <button type="button" className="note-format-menu-item" onPointerDown={e => e.preventDefault()} onMouseDown={e => e.preventDefault()} onClick={openSettings}><Icon name="settings" />编辑工具方案</button>
    </div>, document.body)}
    {settings && createPortal(<dialog className="note-format-settings" ref={settingsDialog} onCancel={e => { e.preventDefault(); setSettings(false); }} aria-label="编辑工具方案">
      <header><h2>编辑工具方案</h2><button type="button" aria-label="关闭" onClick={() => setSettings(false)}><Icon name="close" /></button></header>
      <label className="note-format-plan-select">当前方案<select value={current.id} onChange={e => { setCurrentId(e.target.value); update({ ...store, currentId: e.target.value }); }}>{store.plans.map(p => <option key={p.id} value={p.id}>{p.name}{p.id === store.defaultId ? ' · 默认' : ''}</option>)}</select></label>
      <div className="note-format-plan-actions"><button type="button" onClick={() => create(false)}>新建</button><button type="button" onClick={() => create(true)}>复制</button><button type="button" disabled={current.id === store.defaultId} onClick={() => update({ ...store, defaultId: current.id })}>设为默认</button><button type="button" disabled={current.id === store.defaultId} onClick={() => { setCurrentId(store.defaultId); update({ ...store, currentId: store.defaultId }); }}>使用默认</button><button type="button" disabled={store.plans.length <= 1} onClick={remove}>删除</button></div>
      <label className="note-format-plan-select">名称<input value={current.name} maxLength={40} onChange={e => { if (e.target.value.trim()) edit({ name: e.target.value }); }} /></label>
      <div className="note-format-order" aria-label="工具排序" ref={orderList}>
        {current.order.map((id, index) => { const tool = metadata.get(id)!; const available = supported.has(id); return <div className="note-format-order-row" key={id}>
          <label><input type="checkbox" checked={current.enabled.includes(id)} disabled={!available} onChange={e => edit({ enabled: e.target.checked ? [...current.enabled, id] : current.enabled.filter(x => x !== id) })} /><span>{tool.label}</span>{!available && <small>暂不可用</small>}</label>
          <span className="note-format-order-buttons"><button className="note-format-grip" type="button" title="拖动排序" aria-label={`拖动${tool.label}排序`} onPointerDown={e => startDrag(e, id, index)} onPointerMove={dragMove} onPointerUp={e => finishDrag(e)} onPointerCancel={e => finishDrag(e, true)} onLostPointerCapture={e => finishDrag(e, true)}>⠿</button><button type="button" disabled={index === 0} aria-label={`上移${tool.label}`} onClick={() => edit({ order: moveNoteTool(current.order, id, index - 1) })}>↑</button><button type="button" disabled={index === current.order.length - 1} aria-label={`下移${tool.label}`} onClick={() => edit({ order: moveNoteTool(current.order, id, index + 1) })}>↓</button></span>
        </div>; })}
      </div>
      <details className="note-format-candidates"><summary>尚未接入的工具</summary><div>{['文字颜色','文字高亮','对齐','缩进','公式 KaTeX','Mermaid','MDX 组件','嵌入文件','PDF','附件','收藏块','折叠','脚注','目录','导出','查找替换'].map(name => <span key={name}>{name}</span>)}</div></details>
      {error && <p role="alert">{error}</p>}
    </dialog>, document.body)}
  </div>;
}
