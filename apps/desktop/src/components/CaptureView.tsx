import { confirmAction, confirmNoteDelete } from './ActionDialog';
import * as React from 'react';
import { createPortal } from 'react-dom';
import type { Capture, DesktopColumn, DesktopSnapshot, TriageResult } from '../lib/desktop';
import type { PartialTriageState } from '../hooks/useDesktop';
import { formatCaptureTime } from '../lib/format';
import { Icon } from './Icon';
import { SubViewHeader } from './SubViewHeader';
import { NoteWorkspace, clearNoteInk, flushNoteInk, flushNoteText } from './NoteWorkspace';
import { reading } from '../lib/reading';
import { noteDraftFor, discardNoteDraft } from '../lib/noteDraft';
import './NoteList.css';

interface CaptureViewProps {
  slim?: boolean;
  triageUnavailable?: boolean;
  snapshot: DesktopSnapshot | null;
  captures: Capture[];
  capturesLoading: boolean;
  busyKeys: Set<string>;
  partialTriages: Record<string, PartialTriageState>;
  readOnly: boolean;
  onAppend: (text: string) => Promise<Capture | null>;
  onPersist: (id: string, text: string, expected: string,rich?:import('../lib/noteDraft').RichRevision) => Promise<boolean>;
  onDelete: (id: string) => Promise<boolean>;
  onTriage: (id: string, column: string) => Promise<TriageResult | null>;
  /** 仍可从收件箱进入同一随记数据源。 */
  onBack?: () => void;
}

interface TriageColumnPickerProps {
  value: string;
  columns: DesktopColumn[];
  disabled: boolean;
  onChange: (column: string) => void;
}

interface PickerPosition {
  left: number;
  width: number;
  top?: number;
  bottom?: number;
}

/**
 * Narrow-screen-safe column picker. The native `<select>` popup is drawn by the
 * OS (blue highlight, 12px rows) and its arrow cannot be placed by the app, so
 * the triage target uses an app-owned listbox: readable type, 44px rows on
 * touch, and the check mark sits at the end of the selected row.
 */
function TriageColumnPicker({ value, columns, disabled, onChange }: TriageColumnPickerProps) {
  const [open, setOpen] = React.useState(false);
  const [activeIndex, setActiveIndex] = React.useState(0);
  const [position, setPosition] = React.useState<PickerPosition | null>(null);
  const triggerRef = React.useRef<HTMLButtonElement>(null);
  const listRef = React.useRef<HTMLDivElement>(null);
  const listId = React.useId();
  const selectedIndex = Math.max(0, columns.findIndex((item) => item.id === value));
  const selected = columns.find((item) => item.id === value);

  const measure = React.useCallback(() => {
    const trigger = triggerRef.current;
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const width = Math.max(rect.width, 208);
    const left = Math.min(Math.max(10, rect.left), Math.max(10, window.innerWidth - width - 10));
    const estimated = Math.min(columns.length * 46 + 12, 336);
    const above = window.innerHeight - rect.bottom < estimated + 12 && rect.top > window.innerHeight - rect.bottom;
    setPosition(
      above
        ? { left, width, bottom: window.innerHeight - rect.top + 6 }
        : { left, width, top: rect.bottom + 6 },
    );
  }, [columns.length]);

  const close = React.useCallback((restoreFocus: boolean) => {
    setOpen(false);
    if (restoreFocus) triggerRef.current?.focus();
  }, []);

  React.useEffect(() => {
    if (!open) return;
    measure();
    const dismiss = () => setOpen(false);
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (listRef.current?.contains(target) || triggerRef.current?.contains(target)) return;
      dismiss();
    };
    const onScroll = (event: Event) => {
      // Scrolling inside the list (to reach the active row) must not close it.
      if (event.target instanceof Node && listRef.current?.contains(event.target)) return;
      dismiss();
    };
    window.addEventListener('resize', dismiss);
    window.addEventListener('scroll', onScroll, true);
    document.addEventListener('pointerdown', onPointerDown);
    return () => {
      window.removeEventListener('resize', dismiss);
      window.removeEventListener('scroll', onScroll, true);
      document.removeEventListener('pointerdown', onPointerDown);
    };
  }, [open, measure]);

  React.useEffect(() => {
    if (!open || !position) return;
    listRef.current?.focus();
    listRef.current?.querySelector<HTMLElement>('[data-active="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [open, position, activeIndex]);

  const pick = (column: string) => {
    onChange(column);
    close(true);
  };

  const onListKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape' || event.key === 'Tab') {
      if (event.key === 'Escape') event.preventDefault();
      close(true);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((index) => Math.min(columns.length - 1, Math.max(0, index + (event.key === 'ArrowDown' ? 1 : -1))));
    } else if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault();
      setActiveIndex(event.key === 'Home' ? 0 : columns.length - 1);
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      const column = columns[activeIndex];
      if (column) pick(column.id);
    }
  };

  return (
    <div className="column-picker">
      <button
        ref={triggerRef}
        type="button"
        className={`column-picker__trigger${open ? ' is-open' : ''}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-label="选择目标列"
        disabled={disabled || !columns.length}
        onClick={() => (open ? close(false) : (setActiveIndex(selectedIndex), setOpen(true)))}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
          event.preventDefault();
          if (open) return;
          setActiveIndex(selectedIndex);
          setOpen(true);
        }}
      >
        <span className="column-picker__value">{selected?.name ?? '选择列'}</span>
        <Icon name="chevron" />
      </button>
      {open && position
        ? createPortal(
            <div
              ref={listRef}
              id={listId}
              className="column-picker__menu"
              role="listbox"
              aria-label="选择目标列"
              tabIndex={-1}
              style={{ left: position.left, width: position.width, top: position.top, bottom: position.bottom }}
              onKeyDown={onListKeyDown}
            >
              {columns.map((column, index) => (
                <div
                  key={column.id}
                  role="option"
                  aria-selected={column.id === value}
                  data-active={index === activeIndex}
                  className={`column-picker__option${column.id === value ? ' is-selected' : ''}${index === activeIndex ? ' is-active' : ''}`}
                  onPointerEnter={() => setActiveIndex(index)}
                  onClick={() => pick(column.id)}
                >
                  <span>{column.name}</span>
                  {column.id === value && <Icon name="check" />}
                </div>
              ))}
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

function noteTitle(text: string): string {
  return text.split('\n').find(line => line.trim())?.trim().replace(/^#+\s*/, '').slice(0, 90) || '未命名随记';
}

/** Compact titles are mnemonic, never ordinal (reordering does not rename them). */
function noteAbbreviations(captures: Capture[]): Map<string, string> {
  const entries = captures.map(capture => {
    const characters = Array.from(noteTitle(capture.text)).filter(ch => /[\p{L}\p{N}]/u.test(ch));
    const first = characters[0] ?? '记';
    const short = /^[A-Za-z0-9]$/.test(first) ? characters.slice(0, 2).join('') : first;
    return { id: capture.id, characters, short };
  });
  return new Map(entries.map(entry => {
    const conflict = entries.some(other => other.id !== entry.id && other.short.toLowerCase() === entry.short.toLowerCase());
    const distinct = conflict ? entry.characters.slice(1).find(ch =>
      entries.every(other => other.id === entry.id || other.short !== entry.short || !other.characters.includes(ch))) : undefined;
    return [entry.id, distinct ? entry.characters[0] + distinct : conflict ? entry.characters.slice(0, 2).join('') || entry.short : entry.short];
  }));
}

export function CaptureView({
  slim = false,
  snapshot,
  captures,
  capturesLoading,
  busyKeys,
  partialTriages,
  readOnly,
  onAppend,
  onPersist,
  onDelete,
  onTriage,
  triageUnavailable = false,
  onBack,
}: CaptureViewProps) {
  const [draft, setDraft] = React.useState('');
  const [newError, setNewError] = React.useState('');
  const [newCopyFallback, setNewCopyFallback] = React.useState(false);
  const [newCopied, setNewCopied] = React.useState(false);
  const [selected, setSelected] = React.useState<{id:string;text:string}|null>(null);
  const [creating, setCreating] = React.useState(false);
  const [initialMode, setInitialMode] = React.useState<'write'|'pen'>('write');
  const [opening, setOpening] = React.useState(false);
  const [openError, setOpenError] = React.useState('');
  const [confirmTriage, setConfirmTriage] = React.useState(false);
  const [column, setColumn] = React.useState('');
  const [mobileDetail, setMobileDetail] = React.useState(false);
  const [listCollapsed, setListCollapsed] = React.useState(() => {
    try { return localStorage.getItem('virgo.noteListCollapsed') === 'true'; }
    catch { return false; }
  });
  const [railMode, setRailMode] = React.useState<'notes'|'tools'>('tools');
  const listRef = React.useRef<HTMLDivElement>(null);
  const shortcuts = React.useMemo(() => noteAbbreviations(captures), [captures]);
  const toggleList = () => {
    const next = !listCollapsed;
    setListCollapsed(next);
    if (next) setRailMode('tools');
    try { localStorage.setItem('virgo.noteListCollapsed', String(next)); }
    catch { /* The current session still works if localStorage is unavailable. */ }
  };
  const onListKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
    const buttons = Array.from(listRef.current?.querySelectorAll<HTMLButtonElement>('button.capture-summary__open:not(:disabled)') ?? []);
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (index < 0 || buttons.length === 0) return;
    event.preventDefault();
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 :
      Math.max(0, Math.min(buttons.length - 1, index + (event.key === 'ArrowDown' ? 1 : -1)));
    buttons[next]?.focus();
    buttons[next]?.scrollIntoView({ block: 'nearest' });
  };
  const columns = triageUnavailable ? [] : snapshot?.columns ?? [];
  const sequence = React.useRef(0);
  const appending = React.useRef(false);
  const current = captures.find(c => c.id === selected?.id);
  React.useEffect(()=>{if(!columns.some(c=>c.id===column))setColumn(columns.find(c=>!c.done)?.id??columns[0]?.id??'');},[columns,column]);
  const flushCurrent = async () => !selected || (await flushNoteText(selected.id) && await flushNoteInk(selected.id));
  const open = async (id:string) => {
    if (id === selected?.id) {setMobileDetail(true);return;}
    if (!(await flushCurrent())) return;
    const request = ++sequence.current;setOpening(true);setOpenError('');
    try {
      const detail=await reading.get(id);
      if(request !== sequence.current)return;
      if(detail.kind!=='note')throw new Error('该条目不是随记');
      setInitialMode('write');setSelected({id,text:detail.markdown??''});setCreating(false);setMobileDetail(true);
    } catch {if(request === sequence.current)setOpenError('无法读取随记，请重试。');}
    finally{if(request===sequence.current)setOpening(false);}
  };
  const startNew=async()=>{if(!(await flushCurrent()))return;++sequence.current;setSelected(null);setCreating(true);setMobileDetail(true);};
  const back=async()=>{if(await flushCurrent()){if(creating&&draft.trim()&&!(await confirmAction('返回随记列表？','新随记尚未存入，返回后保留当前草稿。','返回列表',false)))return;setMobileDetail(false);}};
  const submit = async () => {
    if (readOnly || !draft.trim() || busyKeys.has('capture:new') || appending.current) return;
    appending.current=true;
    const value = draft;
    setNewError('');
    const created = await onAppend(value);
    if (created) {setInitialMode('write');setSelected({id:created.id,text:value});setDraft(current=>current===value?'':current);setCreating(false);setMobileDetail(true);}
    else setNewError('未能确认随记已存入，请先检查列表；原稿仍保留。');
    appending.current=false;
  };
  const createHandwriting = async () => {
    if (readOnly || appending.current || !(await flushCurrent())) return;
    appending.current=true;setNewError('');
    try {
      const title='# 手写随记';const created=await onAppend(title);
      if(!created){setNewError('未能创建手写随记，请重试。');return;}
      setInitialMode('pen');setSelected({id:created.id,text:title});setCreating(false);setMobileDetail(true);
    }finally{appending.current=false;}
  };
  const deleteSelected = async () => {
    if(!selected||!(await flushCurrent()))return;
    const target=selected;
    if(!(await confirmNoteDelete(target.text)))return;
    if(await onDelete(target.id)){discardNoteDraft(target.id);clearNoteInk(target.id);setSelected(null);setMobileDetail(false);}
  };
  const doTriage=async()=>{
    if(!selected||!column||!(await flushCurrent()))return;
    const result=await onTriage(selected.id,column);
    if(result){setConfirmTriage(false);if(result.status==='completed'){setSelected(null);setMobileDetail(false);}}
  };
  return <section className="capture-view capture-writing" aria-labelledby="capture-title" data-detail={mobileDetail} data-selected={Boolean(selected)} data-list-collapsed={listCollapsed} data-rail-mode={railMode}>
    <SubViewHeader crumbs={[{label:'收件箱',onClick:()=>void(async()=>{if(await flushCurrent())onBack?.();})()},{label:'随记'}]} onBack={()=>void(async()=>{if(await flushCurrent())onBack?.();})()} backLabel="返回收件箱"/>
    <header className="view-heading view-heading--capture"><div className="view-heading__title"><h1 id="capture-title">随记</h1><p className="view-heading__meta">{captures.length} 条随记 · 个人收件箱</p></div></header>
    <div className="capture-writing__grid">
      <aside className="capture-writing__list" aria-label="个人随记">
        <div className="capture-writing__listhead">
          <div className="capture-writing__listbar">
            <h2>随记 <small>{captures.length}</small></h2>
            <button type="button" className="capture-writing__listnew text-action" aria-label="新建随记" title="新建随记" onClick={()=>void startNew()} disabled={readOnly||opening}><Icon name="plus"/></button>
            <button type="button" className="capture-writing__collapse text-action" aria-label={listCollapsed?'展开索引':'折叠索引'} title={listCollapsed?'展开索引':'折叠索引'} aria-expanded={!listCollapsed} onClick={toggleList}><Icon name={listCollapsed?'panel-right-collapsed':'panel-right'}/></button>
          </div>
          <button type="button" className="capture-writing__newink text-action" onClick={()=>void createHandwriting()} disabled={readOnly||opening||busyKeys.has('capture:new')}>新建手写</button>
        </div>
        <button type="button" className="capture-writing__rail-switch text-action" aria-label={railMode==='tools'?'切换到随记索引':'切换到编辑工具'} title={railMode==='tools'?'切换到随记索引':'切换到编辑工具'} onClick={()=>setRailMode(mode=>mode==='tools'?'notes':'tools')}><Icon name={railMode==='tools'?'capture':'settings'}/></button>
        <div className="capture-writing__format-dock" data-note-format-dock/>
        {capturesLoading?<p role="status">正在读取随记…</p>:captures.length? <div className="capture-list" ref={listRef} onKeyDown={onListKeyDown}>{captures.map(c=><article key={c.id} className={`capture-item capture-summary${selected?.id===c.id?' is-selected':''}`}>
          <button type="button" className="capture-summary__open" aria-pressed={selected?.id===c.id} aria-label={noteTitle(c.text)} title={noteTitle(c.text)+' · '+formatCaptureTime(c.created_at)} onClick={()=>void open(c.id)} disabled={opening}>
            <span className="capture-summary__shortcut" aria-hidden="true">{shortcuts.get(c.id)}</span>
            <strong>{noteTitle(c.text)}</strong><span className="capture-summary__excerpt">{c.text.slice(0,160)}</span><time>{formatCaptureTime(c.created_at)}</time>
          </button>
        </article>)}</div>:<p>暂无随记。可以直接记录个人想法。</p>}
        <p className="note-hint">摘要列表不会展开长文。分拣后原话仍留存在收件箱。</p>
      </aside>
      <main className="capture-writing__detail">
        <button type="button" className="text-action capture-writing__back" onClick={()=>void back()}>‹ 随记列表</button>
        {openError&&<p role="alert" className="note-error">{openError}</p>}
        {opening?<p role="status">正在打开随记…</p>:creating||!selected?<form className="inline-capture note-new" onSubmit={event=>{event.preventDefault();void submit();}}>
          <label htmlFor="inline-capture-text">记下一件还没想清楚的事</label>
          <textarea id="inline-capture-text" className="note-writing" value={draft} onChange={event=>setDraft(event.target.value)} onKeyDown={event=>{if(event.key==='Enter'&&(event.metaKey||event.ctrlKey)&&!event.nativeEvent.isComposing){event.preventDefault();void submit();}}} placeholder={readOnly?'只读模式下不能新增随记':'直接输入或长按粘贴长文，保留 Markdown 和换行…'} disabled={readOnly} rows={12}/>
          {newError&&<p role="alert" className="note-error">{newError}</p>}
          {newCopied&&<p role="status">已复制全文</p>}
          {newCopyFallback&&<textarea aria-label="新随记全文复制备选文本" readOnly value={draft}/>}
          <div className="inline-capture__footer"><span>个人记录无需项目。存入后可自动保存编辑。</span><button type="button" className="text-action" onClick={()=>void(async()=>{try{await navigator.clipboard.writeText(draft);setNewCopied(true);}catch{setNewCopyFallback(true);}})()}>全文复制</button><button className="solid-action" type="submit" disabled={readOnly||!draft.trim()||busyKeys.has('capture:new')}>{busyKeys.has('capture:new')?'保存中':'存入随记'}</button></div>
        </form>:<NoteWorkspace key={selected.id} id={selected.id} onBack={()=>void back()} initialMode={initialMode} initial={selected.text} persist={onPersist} readOnly={readOnly} onDelete={deleteSelected} triage={!slim && <div className="note-triage">
          {partialTriages[selected.id]?<div className="partial-success" role="status"><strong>任务已创建，随记仍保留</strong><p>请勿重复分拣。{partialTriages[selected.id].message}</p></div>:<><p>只有明确确认才创建项目任务，原随记留档。</p>{triageUnavailable||!snapshot?<p className="note-hint">分拣前请选择可写任务来源。个人随记仍可编辑。</p>:<>
            <TriageColumnPicker value={column} columns={columns} disabled={readOnly||!columns.length||busyKeys.has(`capture:${selected.id}`)} onChange={setColumn}/>
            <button className="text-action text-action--primary" type="button" disabled={readOnly||!column||!current||busyKeys.has(`capture:${selected.id}`)} onClick={()=>void(async()=>{if(await flushCurrent())setConfirmTriage(true);})()}>分拣全文为任务</button>
          </>}</>}
        </div>}/>}
      </main>
    </div>
    {confirmTriage&&selected&&<TriageConfirm text={noteDraftFor(selected.id,selected.text,(t,expected,rich)=>onPersist(selected.id,t,expected,rich)).snapshot().text} target={columns.find(c=>c.id===column)?.name??column} busy={busyKeys.has(`capture:${selected.id}`)} onCancel={()=>setConfirmTriage(false)} onConfirm={()=>void doTriage()}/>}
  </section>;
}

function TriageConfirm({text,target,busy,onCancel,onConfirm}:{text:string;target:string;busy:boolean;onCancel:()=>void;onConfirm:()=>void}){
  const dialog=React.useRef<HTMLDialogElement>(null);
  React.useEffect(()=>{dialog.current?.showModal();},[]);
  return <dialog ref={dialog} className="note-triage-dialog" aria-label="确认分拣全文" onCancel={e=>{e.preventDefault();if(!busy)onCancel();}}><h2>确认分拣全文</h2><p>目标列：{target}。创建任务后原随记仍留档；不会自动重复分拣。</p><textarea aria-label="将写入的任务正文" readOnly value={text}/><div><button className="text-action" disabled={busy} onClick={onCancel}>取消</button><button className="solid-action" disabled={busy} onClick={onConfirm}>确认创建任务</button></div></dialog>;
}
