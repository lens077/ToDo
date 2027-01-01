import { confirmAction } from './ActionDialog';
import * as React from 'react';
import {Icon} from './Icon';
import {reading} from '../lib/reading';
import {noteDraftFor, attachNoteDraft, discardNoteDraft, pendingNoteDraft, registerNoteEditor, type NoteDraft} from '../lib/noteDraft';
import {decodeInk,encodeInk,type Stroke} from '../lib/noteInk';
import type {EditorApi} from './BlockSuiteNote';
const Editor=React.lazy(()=>import('./BlockSuiteNote').then(m=>({default:m.BlockSuiteNote})));
type Mode='write'|'read'|'pen';
interface Props {id:string;initial:string;initialMode?:Mode;readOnly?:boolean;persist:(id:string,markdown:string,expected:string,rich?:import('../lib/noteDraft').RichRevision)=>Promise<boolean>;onClose?:()=>void;onBack?:()=>void;onDelete?:()=>void|Promise<void>;triage?:React.ReactNode;}
const inkKey=(id:string)=>'note-ink:'+id;
export const clearNoteInk=(id:string)=>discardNoteDraft(inkKey(id));
export const flushNoteInk=async(id:string)=>await(pendingNoteDraft(inkKey(id))?.flush()??Promise.resolve(true));
const unloadedInk={text:'[]',status:'saved' as const,error:''};
const editors=new Map<string,EditorApi>();
export function activeNoteEditors(){return editors.size;}
export async function flushAllNoteEditors(){for(const id of editors.keys()){if(!(await flushNoteText(id))||!(await flushNoteInk(id)))return false;}return true;}
export async function flushNoteText(id:string){const editor=editors.get(id);if(editor&&!(await editor.flush()))return false;return await(pendingNoteDraft(id)?.flush()??Promise.resolve(true));}
export function NoteWorkspace({id,initial,initialMode='write',readOnly=false,persist,onClose,onBack,onDelete,triage}:Props){
 const entry=React.useMemo(()=>noteDraftFor(id,initial,(t,expected,rich)=>persist(id,t,expected,rich)),[id]);
 entry.setPersist((t,expected,rich)=>persist(id,t,expected,rich));
 React.useEffect(()=>attachNoteDraft(id,entry),[entry,id]);
 const {text,status,error,rich}=React.useSyncExternalStore(entry.subscribe,entry.snapshot,entry.snapshot);
 const [richSource,setRichSource]=React.useState<string|null|undefined>(undefined);
 const [mode,setMode]=React.useState<Mode>(initialMode),[source,setSource]=React.useState(()=>entry.snapshot().text),[generation,setGeneration]=React.useState(0);
 const apiRef=React.useRef<EditorApi|null>(null);
 const [fallbackValue,setFallbackValue]=React.useState('');
 const [copyState,setCopyState]=React.useState(''),[fallback,setFallback]=React.useState(false),fallbackRef=React.useRef<HTMLTextAreaElement>(null);
 const [issue,setIssue]=React.useState(''),[candidate,setCandidate]=React.useState<string|undefined>();
 const [structureDraft,setStructureDraft]=React.useState<string|undefined>();
 const original=React.useMemo(()=>{try{return rich?JSON.parse(rich).original as string:undefined;}catch{return undefined;}},[rich]);
 React.useEffect(()=>{let stop=false;void reading.noteRich(id).then(r=>{if(!stop){entry.acceptRich(r);setRichSource(r);}}).catch(()=>{if(!stop)setIssue('无法读取随记结构，原文未修改。');});return()=>{stop=true};},[id,generation]);

 const [inkEntry,setInkEntry]=React.useState<NoteDraft|null>(null),[inkError,setInkError]=React.useState(''),[inkLoad,setInkLoad]=React.useState(0);
 const inkSnapshot=React.useSyncExternalStore(inkEntry?.subscribe??(()=>()=>{}),inkEntry?.snapshot??(()=>unloadedInk),inkEntry?.snapshot??(()=>unloadedInk));
 const strokes=React.useMemo(()=>{try{return decodeInk(inkSnapshot.text);}catch{return [];}},[inkSnapshot.text]);
 React.useEffect(()=>{
  let stopped=false;setInkError('');
  void reading.noteInk(id).then(raw=>{
   decodeInk(raw);if(stopped)return;
   const ink=noteDraftFor(inkKey(id),raw,async(next,expected)=>{try{await reading.noteInkUpdate(id,next,expected);return true;}catch{return false;}});
   ink.acceptServer(raw);setInkEntry(ink);
  }).catch(()=>{if(!stopped)setInkError('无法读取笔迹，原数据未修改。');});
  return()=>{stopped=true;};
 },[id,inkLoad]);
 React.useEffect(()=>inkEntry?attachNoteDraft(inkKey(id),inkEntry):undefined,[id,inkEntry]);
 React.useEffect(()=>registerNoteEditor(id,()=>apiRef.current?.dirty()??false),[id]);
 const onApi=React.useCallback((api:EditorApi|null)=>{if(api)editors.set(id,api);else editors.delete(id);},[id]);
 // Android's WebView can pan the visual viewport instead of resizing the layout
 // viewport for the IME. Keep the note controls in the actual visible window.
 React.useEffect(()=>{
  const viewport=window.visualViewport;if(!viewport)return;
  const root=document.documentElement;
  const clear=()=>{root.removeAttribute('data-note-ime');root.style.removeProperty('--note-ime-height');root.style.removeProperty('--note-ime-top');};
  const update=()=>{
   if(innerWidth>719||Math.abs(viewport.scale-1)>0.01||innerHeight-viewport.height<100){clear();return;}
   root.style.setProperty('--note-ime-height',`${viewport.height}px`);
   root.style.setProperty('--note-ime-top',`${viewport.offsetTop}px`);
   root.setAttribute('data-note-ime','true');
  };
  viewport.addEventListener('resize',update);viewport.addEventListener('scroll',update);update();
  return()=>{viewport.removeEventListener('resize',update);viewport.removeEventListener('scroll',update);clear();};
 },[]);
 const [showActions,setShowActions]=React.useState(false);
 const [focus,setFocus]=React.useState(initialMode==='pen');
 const [mediaPending,setMediaPending]=React.useState(false);
 // Refresh clean editor on authoritative external changes; never replace a pending rich-text draft.
 React.useEffect(()=>{if(initial!==entry.snapshot().text&&!entry.dirty&&!apiRef.current?.dirty()){entry.acceptServer(initial);setSource(initial);setRichSource(undefined);setGeneration(n=>n+1);}},[initial,entry]);
 const title=text.split('\n').find(l=>l.trim())?.trim().replace(/^#+\s*/,'').slice(0,100)||'未命名随记';
 const updateInk=(next:Stroke[])=>{
  if(!inkEntry||readOnly)return false;
  try{inkEntry.edit(encodeInk(next));setInkError('');return true;}catch{setInkError('笔迹达到上限，原数据已保留。');return false;}
 };
 const flush=async()=>!apiRef.current||await apiRef.current.flush();
 const persistAll=async()=>await flush()&&await entry.flush()&&await flushNoteInk(id);
 const changeMode=async(next:Mode)=>{if(await persistAll()){setCopyState('');setShowActions(false);setMode(next);if(next==='pen')setFocus(true);else if(mode==='pen')setFocus(false);}};
 const copy=async(value?:string)=>{
  if(value===undefined&&!(await flush())){setCopyState('当前编辑稿尚未转换，请复制编辑稿。');return;}
  try{await navigator.clipboard.writeText(value??entry.snapshot().text);setCopyState(value===undefined?'已复制全文':'已复制编辑稿');}
  catch{setFallbackValue(value??entry.snapshot().text);setFallback(true);setCopyState('请手动复制。');}
 };
 React.useEffect(()=>{if(fallback){fallbackRef.current?.focus();fallbackRef.current?.select();}},[fallback]);
 const reset=async()=>{
  if(!(await confirmAction('读取已保存版本？','当前编辑稿将被已保存版本替换。','读取版本')))return;
  try{const detail=await reading.get(id);entry.replaceWithServer(detail.markdown??'');setSource(detail.markdown??'');setRichSource(undefined);setGeneration(n=>n+1);setIssue('');setCandidate(undefined);setStructureDraft(undefined);}catch{setCopyState('读取失败，当前草稿仍保留。');}
 };
 const finish=async()=>{if(await persistAll())onClose?.();};
 return <section className="note-workspace note-workspace--bs" aria-label="随记工作台" data-mode={mode} data-focus={focus}>
  <div className="note-workspace__toolbar">
   {onBack&&<button type="button" className="bs-mobile-back" aria-label="随记列表" onClick={onBack}><Icon name="back"/></button>}
   <h2 className="bs-note-title" title={title}>{title}</h2>
   <div className="note-modes" role="group" aria-label="记录模式">{(['write','read','pen']as const).map((m,i)=><button key={m} type="button" aria-pressed={m===mode} className={m===mode?'is-active':''} onPointerDown={e=>{if(m==='pen')e.preventDefault();}} onClick={()=>{if(m==='pen'){if(mode!=='pen')apiRef.current?.beginInk();}else void changeMode(m);}}>{['编辑','阅读','手写'][i]}</button>)}</div>
   <div className="note-workspace__actions" data-menu-open={showActions}><span className="note-status" data-state={issue?'error':mode==='pen'?(mediaPending||status==='saving'?'saving':inkSnapshot.status):status} role="status">{issue?'未保存':mode==='pen'?(mediaPending||status==='saving'?'保存中…':!inkEntry?'读取笔迹…':inkSnapshot.status==='saved'?'✓ 本机笔迹已保存':inkSnapshot.status==='error'?'笔迹未保存':'保存中…'):status==='saved'?'✓ 文字已保存':status==='error'?'未保存':'保存中…'}</span><button type="button" className="bs-note-actions-toggle" aria-label="更多随记操作" aria-expanded={showActions} onClick={()=>setShowActions(open=>!open)}><Icon name="more"/></button><div className="bs-note-action-menu" onClick={()=>setShowActions(false)}><button type="button" className="text-action" onClick={()=>void copy()}>全文复制</button><button type="button" className="text-action" disabled={readOnly} onClick={()=>void persistAll()}>保存</button>{original!==undefined&&original!==text&&<button type="button" className="text-action" title="复制首次富文本编辑前的原始 Markdown" onClick={()=>void copy(original)}>复制原文</button>}<button type="button" className="text-action" aria-pressed={focus} onClick={()=>setFocus(f=>!f)}>{focus?'退出专注':'专注'}</button>{onClose&&<button type="button" className="text-action" onClick={()=>void finish()}>保存并关闭</button>}</div></div>
  </div>
  <div className="note-workspace__body" onPointerDown={()=>setShowActions(false)} onKeyDown={e=>{if((e.ctrlKey||e.metaKey)&&e.key==='Enter'&&!e.nativeEvent.isComposing){e.preventDefault();void (onClose?finish():persistAll());}}}>
   {(issue||error)&&<div className="note-error" role="alert">{issue||error}{candidate&&<button className="text-action" onClick={()=>void copy(candidate)}>复制编辑稿</button>}{(structureDraft||rich)&&<button className="text-action" onClick={()=>void copy(structureDraft??rich)}>复制结构稿</button>}<button className="text-action" onClick={()=>void reset()}>读取已保存版本</button></div>}
   {mode==='pen'&&(inkError||inkSnapshot.status==='error')&&<div role="alert" className="note-error">{inkError||'笔迹未保存，当前稿仍保留。'}<button className="text-action" onClick={()=>inkEntry?void flushNoteInk(id):setInkLoad(n=>n+1)}>重试</button></div>}
   {copyState&&<p role="status" className="note-copy-state">{copyState}</p>}
   {strokes.length>0&&mode!=='pen'&&<button type="button" className="text-action" onClick={()=>void changeMode('pen')}>打开历史手写页</button>}
   {fallback&&<div className="note-copy-fallback"><textarea aria-label="全文复制备选文本" ref={fallbackRef} readOnly value={fallbackValue}/><button className="text-action" onClick={()=>setFallback(false)}>关闭</button></div>}
   <React.Suspense fallback={<p role="status">正在打开随记…</p>}>{richSource!==undefined&&<Editor key={generation} source={source} richSource={richSource} mode={mode} readOnly={readOnly||(mode==='pen'&&!inkEntry)} strokes={strokes} onInk={updateInk} onText={(next,rich)=>entry.edit(next,rich)} onIssue={(s,d,structure)=>{setIssue(s);setCandidate(d);setStructureDraft(structure);}} apiRef={apiRef} onApi={onApi} onModeChange={next=>void changeMode(next)} onMediaPending={setMediaPending}/>}</React.Suspense>
   {triage&&<details className="note-more"><summary>分拣</summary>{triage}</details>}
   {onDelete&&<button type="button" className="text-action note-delete" disabled={readOnly||status==='saving'} onClick={()=>void(async()=>{if(await persistAll())await onDelete();})()}>删除</button>}
  </div>
 </section>;
}
