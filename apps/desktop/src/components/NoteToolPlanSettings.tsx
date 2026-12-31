import * as React from 'react';
import { Icon } from './Icon';
import { NoteToolGlyph } from './NoteToolGlyph';
import { noteTools, moveEnabledNoteTool, removeNoteToolPlan, type NoteToolId, type NoteToolPlan, type NoteToolPlans } from '../lib/noteToolPlans';

const metadata=new Map(noteTools.map(t=>[t.id,t]));
const groups=['全部','文字','结构','插入','技术','导航','历史'] as const;
const catalogOrder:NoteToolId[]=['bold','italic','underline','highlight','strike','color','inline-code','clear','h2','h3','h1','bullets','numbered','task','quote','fold','divider','table','image','ink','link','attach','pdf','webcard','code','language','mermaid','math','footnote','mdx','toc','find','source','backlinks','undo','redo','history'];
const catalog=catalogOrder.map(id=>metadata.get(id)!);
const planGlyph=(id:string)=>id==='recommended'?'star':id==='technical'?'code':id==='writing'?'book':'note';
function Glyph({id}:{id:NoteToolId}){return <NoteToolGlyph glyph={metadata.get(id)!.glyph}/>;}
const copyPlan=(plan:NoteToolPlan):NoteToolPlan=>({...plan,order:[...plan.order],enabled:[...plan.enabled]});
const samePlan=(a:NoteToolPlan,b:NoteToolPlan)=>JSON.stringify(a.order)===JSON.stringify(b.order)&&JSON.stringify(a.order.filter(id=>a.enabled.includes(id)))===JSON.stringify(b.order.filter(id=>b.enabled.includes(id)));

interface Props{
 store:NoteToolPlans; current:NoteToolPlan; supported:ReadonlySet<NoteToolId>;
 onUpdate:(store:NoteToolPlans)=>boolean; onClose:()=>void;
}

function PlanPrompt({kind,name,plans,onCancel,onSubmit,externalError}:{kind:'new'|'copy'|'rename'|'delete'|'discard';name:string;plans:NoteToolPlan[];onCancel:()=>void;onSubmit:(name:string)=>void;externalError:string}){
 const dialog=React.useRef<HTMLDialogElement>(null);
 const [value,setValue]=React.useState(kind==='copy'?name+' 副本':kind==='rename'?name:'');
 const [error,setError]=React.useState('');
 const confirmOnly=kind==='delete'||kind==='discard';
 React.useEffect(()=>{const el=dialog.current;el?.showModal();return()=>{if(el?.open)el.close();};},[]);
 const title={new:'新建方案',copy:'复制方案',rename:'重命名方案',delete:'删除方案',discard:'放弃未保存更改'}[kind];
 return <dialog ref={dialog} className="note-plan-prompt" aria-label={title} onCancel={e=>{e.preventDefault();e.stopPropagation();onCancel();}}>
  <form onSubmit={e=>{e.preventDefault();const v=value.trim();if(!confirmOnly&&(!v||plans.some(p=>p.name===v&&!(kind==='rename'&&v===name)))){setError(!v?'请输入方案名称':'方案名称已存在');return;}onSubmit(v);}}>
   <h3>{title}</h3>
   {confirmOnly?<p>{kind==='delete'?<>删除「{name}」？</>:<>编辑工具的未保存更改将被放弃。</>}</p>:<label>方案名称<input autoFocus aria-label="方案名称" maxLength={32} value={value} onChange={e=>{setValue(e.target.value);setError('');}}/></label>}
   {(error||externalError)&&<p role="alert" className="note-plan-error">{error||externalError}</p>}
   <div className="note-plan-dialog-actions"><button type="button" onClick={onCancel}>取消</button><button className={confirmOnly?'note-plan-danger':'note-plan-save'} type="submit">{kind==='delete'?'删除':kind==='discard'?'放弃':'确认'}</button></div>
  </form>
 </dialog>;
}

export function NoteToolPlanSettings({store,current,supported,onUpdate,onClose}:Props){
 const dialog=React.useRef<HTMLDialogElement>(null);
 const orderList=React.useRef<HTMLDivElement>(null);
 const [drafts,setDrafts]=React.useState<Record<string,NoteToolPlan>>({});
 const [group,setGroup]=React.useState<string>('全部');
 const [query,setQuery]=React.useState('');
 const [prompt,setPrompt]=React.useState<'new'|'copy'|'rename'|'delete'|'discard'|null>(null);
 const [error,setError]=React.useState('');
 const [notice,setNotice]=React.useState('');
 const [device,setDevice]=React.useState<'desktop'|'tablet'|'phone'>('desktop');
 const [previewMore,setPreviewMore]=React.useState(false);
 const draft=drafts[current.id]??current;
 const selected=draft.order.filter(id=>draft.enabled.includes(id)&&supported.has(id));
 const dirty=!samePlan(current,draft);
 const dirtyAny=Object.entries(drafts).some(([id,plan])=>store.plans.some(p=>p.id===id&&!samePlan(p,plan)));
 const [miniCapacity,setMiniCapacity]=React.useState(7), mini=React.useRef<HTMLDivElement>(null);
 const [previewCapacity,setPreviewCapacity]=React.useState(7), preview=React.useRef<HTMLDivElement>(null);
 const drag=React.useRef<{pointer:number;id:NoteToolId;from:number;target:number;offsetY:number;y:number;rows:HTMLElement[];rects:{top:number;height:number}[];overlay:HTMLElement;frame:number;handle:HTMLElement}|null>(null);
 const cancelDrag=()=>{const d=drag.current;if(!d)return;if(d.frame)cancelAnimationFrame(d.frame);d.rows.forEach(row=>{row.style.transform='';row.classList.remove('note-format-drag-source');});d.overlay.remove();orderList.current?.classList.remove('note-format-dragging');drag.current=null;if(d.handle.hasPointerCapture(d.pointer))d.handle.releasePointerCapture(d.pointer);};
 React.useEffect(()=>{const el=dialog.current;el?.showModal();return()=>{cancelDrag();if(el?.open)el.close();};},[]);
 React.useLayoutEffect(()=>{
  const observer=new ResizeObserver(()=>{
   if(mini.current){const s=getComputedStyle(mini.current);const available=mini.current.clientWidth-parseFloat(s.paddingLeft)-parseFloat(s.paddingRight);setMiniCapacity(Math.max(0,Math.floor((available+3)/33)-1));}
   if(preview.current){const s=getComputedStyle(preview.current);const vertical=device!=='phone';const avail=(vertical?preview.current.clientHeight:preview.current.clientWidth)-(vertical?parseFloat(s.paddingTop)+parseFloat(s.paddingBottom):parseFloat(s.paddingLeft)+parseFloat(s.paddingRight));const step=(device==='phone'?44:34)+4;setPreviewCapacity(Math.max(0,Math.floor((avail+4)/step)-1));}
  });
  if(mini.current)observer.observe(mini.current);if(preview.current)observer.observe(preview.current);
  return()=>observer.disconnect();
 },[device]);
 const persist=(next:NoteToolPlans,message='')=>{
  if(!onUpdate(next)){setError('无法保存，请检查存储空间。');return false;}
  setError('');setNotice(message);return true;
 };
 const edit=(patch:Partial<NoteToolPlan>)=>{setDrafts(previous=>({...previous,[current.id]:{...(previous[current.id]??copyPlan(current)),...patch}}));setNotice('');};
 const choose=(id:string)=>{cancelDrag();if(id!==current.id)persist({...store,currentId:id});setPreviewMore(false);};
 const toggle=(id:NoteToolId)=>{if(!supported.has(id))return;edit({enabled:draft.enabled.includes(id)?draft.enabled.filter(x=>x!==id):[...draft.enabled,id]});};
 const move=(id:NoteToolId,index:number)=>edit({order:moveEnabledNoteTool(draft.order,selected,id,index)});
 const save=(asDefault:boolean)=>{
  const next={...store,defaultId:asDefault?current.id:store.defaultId,plans:store.plans.map(p=>p.id===draft.id?copyPlan(draft):p)};
  if(persist(next,asDefault?'已保存为默认':'已保存'))setDrafts(old=>{const next={...old};delete next[current.id];return next;});
 };
 const reset=()=>{setDrafts(old=>{const next={...old};delete next[current.id];return next;});setNotice('已恢复已保存版本');};
 const close=()=>{if(drag.current){cancelDrag();return;}if(dirtyAny)setPrompt('discard');else onClose();};
 const submitPrompt=(name:string)=>{
  if(prompt==='discard'){setPrompt(null);onClose();return;}
  if(prompt==='delete'){
   const next=removeNoteToolPlan(store,current.id);
   if(!persist(next,'已删除方案'))return;
   setDrafts(old=>{const result={...old};delete result[current.id];return result;});
  }else if(prompt==='rename'){
   if(!persist({...store,plans:store.plans.map(p=>p.id===current.id?{...p,name}:p)},'已保存'))return;
   setDrafts(old=>old[current.id]?({...old,[current.id]:{...old[current.id],name}}):old);
  }else{
   const id=globalThis.crypto?.randomUUID?.()??`plan-${Date.now()}`;
   const p={...copyPlan(draft),id,name,enabled:prompt==='copy'?[...draft.enabled]:[]};
   if(!persist({...store,currentId:id,plans:[...store.plans,p]},'已保存'))return;
  }
  setPrompt(null);
 };
 const paint=()=>{
  const d=drag.current,list=orderList.current;if(!d||!list)return;d.frame=0;
  const bounds=list.getBoundingClientRect(),edge=30,offset=d.y<bounds.top+edge?-Math.min(16,(bounds.top+edge-d.y)/3):d.y>bounds.bottom-edge?Math.min(16,(d.y-bounds.bottom+edge)/3):0;
  const prev=list.scrollTop;if(offset)list.scrollTop+=offset;
  const center=d.y-d.offsetY+d.rects[d.from].height/2-bounds.top+list.scrollTop;
  let target=d.from,distance=Infinity;
  for(let i=0;i<d.rects.length;i++){const gap=Math.abs(center-(d.rects[i].top+d.rects[i].height/2));if(gap<distance){distance=gap;target=i;}}
  d.target=Math.min(d.rects.length-1,target);
  d.overlay.style.transform=`translate3d(${bounds.left+2}px,${d.y-d.offsetY}px,0)`;
  d.rows.forEach((row,i)=>{if(i===d.from)return;let shift=0;if(i>d.from&&i<=d.target)shift=d.rects[i-1].top-d.rects[i].top;else if(i<d.from&&i>=d.target)shift=d.rects[i+1].top-d.rects[i].top;const next=shift?`translate3d(0,${shift}px,0)`:'';if(row.style.transform!==next)row.style.transform=next;});
  if(list.scrollTop!==prev)d.frame=requestAnimationFrame(paint);
 };
 const startDrag=(e:React.PointerEvent<HTMLButtonElement>,id:NoteToolId,from:number)=>{
  if(e.button!==0||drag.current||!orderList.current||!dialog.current)return;
  e.preventDefault();const list=orderList.current,rows=Array.from(list.querySelectorAll<HTMLElement>('.note-format-order-row')),bounds=list.getBoundingClientRect(),row=rows[from],rect=row.getBoundingClientRect();
  const overlay=row.cloneNode(true) as HTMLElement;overlay.className='note-format-order-row note-format-drag-overlay';overlay.removeAttribute('data-order');overlay.setAttribute('aria-hidden','true');overlay.style.width=rect.width+'px';overlay.style.height=rect.height+'px';dialog.current.append(overlay);
  drag.current={pointer:e.pointerId,id,from,target:from,offsetY:e.clientY-rect.top,y:e.clientY,rows,rects:rows.map(r=>{const b=r.getBoundingClientRect();return {top:b.top-bounds.top+list.scrollTop,height:b.height};}),overlay,frame:0,handle:e.currentTarget};
  row.classList.add('note-format-drag-source');list.classList.add('note-format-dragging');e.currentTarget.setPointerCapture(e.pointerId);paint();
 };
 const dragMove=(e:React.PointerEvent<HTMLButtonElement>)=>{const d=drag.current;if(!d||d.pointer!==e.pointerId)return;d.y=e.clientY;if(!d.frame)d.frame=requestAnimationFrame(paint);};
 const finishDrag=(e:React.PointerEvent<HTMLButtonElement>,cancel=false)=>{const d=drag.current;if(!d||d.pointer!==e.pointerId)return;if(!cancel){d.y=e.clientY;if(d.frame)cancelAnimationFrame(d.frame);paint();}const {id,target,from}=d;cancelDrag();if(!cancel&&target!==from)move(id,target);};
 const renderTool=(id:NoteToolId)=> <span className="note-plan-preview-glyph" key={id} title={metadata.get(id)!.label} aria-label={metadata.get(id)!.label}><Glyph id={id}/></span>;
 const lookup=query.trim().toLowerCase();
 return <dialog className="note-format-settings" ref={dialog} aria-label="编辑工具方案" onCancel={e=>{e.preventDefault();close();}}>
  <header className="note-plan-header"><h2>编辑工具方案</h2><button type="button" className="note-plan-icon" aria-label="关闭" onClick={close}><Icon name="close"/></button></header>
  <div className="note-plan-layout">
   <aside className="note-plan-sidebar">
    <div className="note-plan-section-head"><h3>方案</h3><button type="button" className="note-plan-icon" aria-label="新建方案" title="新建方案" onClick={()=>setPrompt('new')}><Icon name="plus"/></button></div>
    <div className="note-plan-list" aria-label="方案列表">{store.plans.map(p=>{const count=(drafts[p.id]??p).enabled.filter(id=>supported.has(id)).length;const planned=p.id==='technical'?6:p.id==='writing'?5:0;return <button type="button" className="note-plan-card" key={p.id} aria-pressed={p.id===current.id} onClick={()=>choose(p.id)}>
     <span className="note-plan-card-glyph"><NoteToolGlyph glyph={planGlyph(p.id)}/></span><span><strong>{p.name}{p.id===store.defaultId&&<small className="note-plan-default">默认</small>}</strong><small>{count} 项工具{planned>0&&` · ${planned} 未接入`}</small></span></button>;})}</div>
    <div className="note-plan-manage"><button type="button" onClick={()=>setPrompt('copy')}><Icon name="copy"/>复制</button><button type="button" onClick={()=>setPrompt('rename')}><NoteToolGlyph glyph="rename"/>改名</button><button type="button" className="danger-text" disabled={store.plans.length<=1} onClick={()=>setPrompt('delete')}><Icon name="trash"/>删除</button><button type="button" onClick={()=>choose(store.defaultId)} disabled={current.id===store.defaultId}><NoteToolGlyph glyph="star"/>使用默认</button></div>
   </aside>
   <section className="note-plan-library">
    <div className="note-plan-current"><div><h3>{current.name}</h3><small>当前方案{current.id===store.defaultId?' · 默认':` · 默认：${store.plans.find(p=>p.id===store.defaultId)?.name??''}`}</small></div><span className={`note-plan-state ${dirty?'dirty':''}`}>{dirty?'未保存':'已保存'}</span></div>
    <label className="note-plan-search"><NoteToolGlyph glyph="search"/><input aria-label="搜索编辑功能" placeholder="搜索编辑功能" value={query} onChange={e=>setQuery(e.target.value)}/></label>
    <div className="note-plan-tabs" aria-label="功能分组">{groups.map(g=><button type="button" key={g} aria-pressed={group===g} onClick={()=>setGroup(g)}>{g}</button>)}</div>
    <div className="note-plan-features">
     {groups.filter(g=>g!=='全部'&&(group==='全部'||group===g)).map(g=>{const tools=catalog.filter(t=>t.group===g&&(!lookup||t.label.toLowerCase().includes(lookup)||t.id.includes(lookup)));return tools.length>0&&<section key={g}><h4>{g}</h4><div className="note-plan-feature-grid">{tools.map(t=>{const available=supported.has(t.id),on=available&&draft.enabled.includes(t.id);return <button type="button" key={t.id} role="switch" aria-checked={on} aria-label={t.label} disabled={!available} className={`note-plan-feature ${on?'on':''}`} onClick={()=>toggle(t.id)}><span className="note-plan-feature-icon"><Glyph id={t.id}/></span><span className="note-plan-feature-label"><strong>{t.label}</strong><small>{available?'已接入':'未接入'}</small></span><span className="note-plan-switch" aria-hidden="true"/></button>;})}</div></section>;})}
     {!noteTools.some(t=>(group==='全部'||t.group===group)&&(!lookup||t.label.toLowerCase().includes(lookup)||t.id.includes(lookup)))&&<p className="note-plan-empty">没有符合条件的功能</p>}
    </div>
   </section>
   <aside className="note-plan-arrange">
    <div className="note-plan-section-head"><h3>工具栏顺序</h3><small>{selected.length} 项</small></div><div className="note-plan-order-hint"><small>拖动调整</small><small>上下按钮也可排序</small></div>
    <div className="note-plan-mini" ref={mini} aria-label="工具栏实时缩略预览">{selected.slice(0,miniCapacity).map(renderTool)}<span className="note-plan-preview-glyph note-plan-preview-more" title="更多"><Icon name="more"/></span></div>
    <div className="note-format-order" ref={orderList} aria-label="已启用工具顺序">{selected.map((id,index)=><div className="note-format-order-row" key={id} data-order={id}>
     <button type="button" className="note-format-grip" aria-label={`拖动${metadata.get(id)!.label}排序`} onPointerDown={e=>startDrag(e,id,index)} onPointerMove={dragMove} onPointerUp={e=>finishDrag(e)} onPointerCancel={e=>finishDrag(e,true)} onLostPointerCapture={e=>finishDrag(e,true)}><NoteToolGlyph glyph="grip"/></button><span className="note-plan-order-icon"><Glyph id={id}/></span><span className="note-plan-order-label">{metadata.get(id)!.label}{index===previewCapacity&&<small> · 更多</small>}</span>
     <div className="note-format-order-buttons"><button type="button" aria-label={`上移${metadata.get(id)!.label}`} disabled={index===0} onClick={()=>move(id,index-1)}><NoteToolGlyph glyph="up"/></button><button type="button" aria-label={`下移${metadata.get(id)!.label}`} disabled={index===selected.length-1} onClick={()=>move(id,index+1)}><NoteToolGlyph glyph="down"/></button><button type="button" aria-label={`移除${metadata.get(id)!.label}`} onClick={()=>toggle(id)}><Icon name="close"/></button></div></div>)}
     {!selected.length&&<p className="note-plan-empty">启用功能后显示在这里</p>}
    </div>
    <div className="note-plan-footer"><small>预览常用 {Math.min(selected.length,previewCapacity)} · 更多 {Math.max(0,selected.length-previewCapacity)}</small><div className="note-plan-save-row"><button type="button" className="note-plan-save" disabled={!dirty} onClick={()=>save(false)}>保存方案</button><button type="button" disabled={!dirty&&store.defaultId===current.id} onClick={()=>save(true)}>保存为默认</button></div><button type="button" disabled={!dirty} onClick={reset}>撤销未保存更改</button><small role="status">{notice}</small>{error&&<p className="note-plan-error" role="alert">{error}</p>}</div>
   </aside>
  </div>
  <section className="note-plan-preview"><header><h3>实时工具栏预览</h3><div className="note-plan-device">{(['desktop','tablet','phone'] as const).map(d=><button type="button" key={d} aria-pressed={device===d} onClick={()=>{setDevice(d);setPreviewMore(false);}}>{({desktop:'PC',tablet:'平板',phone:'手机'})[d]}</button>)}</div></header>
   <div className="note-plan-device-frame" data-device={device}><div className="note-plan-preview-toolbar" ref={preview}>{selected.slice(0,previewCapacity).map(renderTool)}<button type="button" className="note-plan-preview-glyph note-plan-preview-more" aria-label="预览更多" aria-expanded={previewMore} onClick={()=>setPreviewMore(v=>!v)}><Icon name="more"/></button></div><div className="note-plan-preview-paper"><strong>随记</strong><span>工具栏配置预览</span>{previewMore&&<div className="note-plan-preview-menu"><small>当前方案 · 更多</small>{selected.slice(previewCapacity).map(id=><span key={id}><Glyph id={id}/>{metadata.get(id)!.label}</span>)}{selected.length<=previewCapacity&&<small>暂无</small>}</div>}</div></div>
  </section>
  {prompt&&<PlanPrompt key={prompt} kind={prompt} name={current.name} plans={store.plans} externalError={error} onCancel={()=>{setPrompt(null);setError('');}} onSubmit={submitPrompt}/>}
 </dialog>;
}
