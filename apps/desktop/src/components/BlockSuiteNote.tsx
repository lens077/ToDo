import * as React from 'react';
import {createPortal} from 'react-dom';
import {Icon} from './Icon';
import {NoteFormatToolbar} from './NoteFormatToolbar';
import type {NoteToolId} from '../lib/noteToolPlans';
import {createEmptyDoc, PageEditor,EdgelessEditor} from '@blocksuite/presets';
import {effects as presetEffects} from '@blocksuite/presets/effects';
import {effects as blockEffects} from '@blocksuite/blocks/effects';
import {MarkdownAdapter,getThemeObserver} from '@blocksuite/blocks';
import {Job,type Doc} from '@blocksuite/store';
import {GfxControllerIdentifier} from '@blocksuite/block-std/gfx';
import '@toeverything/theme/style.css';
import {preserveMarkdownEdit,preserveMarkdownAppend} from '../lib/noteMarkdown';
import {type Point,type Stroke,sweepErase,validInk} from '../lib/noteInk';
import {type NoteAssets,type NoteInkBlocks,isValidAssets,isValidInkBlocks,blobToAsset,assetToBlob} from '../lib/noteMedia';
if(!customElements.get('page-editor')){blockEffects();presetEffects();}
type Mode='write'|'read'|'pen';
type Props={source:string;richSource:string|null;mode:Mode;readOnly:boolean;strokes:Stroke[];onInk:(s:Stroke[])=>boolean;onText:(s:string,rich:string)=>void;onIssue:(s:string,draft?:string,structure?:string)=>void;apiRef:React.MutableRefObject<EditorApi|null>;onApi:(api:EditorApi|null)=>void;onModeChange:(mode:Mode)=>void;onMediaPending:(pending:boolean)=>void};
export type EditorApi={beginInk:()=>void;flush:()=>Promise<boolean>;dirty:()=>boolean;dispose:()=>void};
const waitFrame=()=>new Promise<void>(r=>requestAnimationFrame(()=>r()));
async function exportDoc(doc:Doc){
 const job=new Job({collection:doc.collection}),snapshot=job.docToSnapshot(doc);
 if(!snapshot)throw Error('读取编辑稿失败');
 return (await new MarkdownAdapter(job).fromDocSnapshot({snapshot,assets:job.assetsManager})).file;
}
type NativeBlock=NonNullable<ReturnType<Job['blockToSnapshot']>>;
type RichDoc={version:1;markdown:string;original:string;blocks:NativeBlock[]}|{version:2;markdown:string;original:string;blocks:NativeBlock[];assets:NoteAssets;inkBlocks:NoteInkBlocks};
const propKeys:Record<string,readonly string[]>={
 'affine:image':['caption','sourceId','width','height','index','xywh','lockedBySelf','rotate','size'],
 'affine:paragraph':['type','text','collapsed'],'affine:list':['type','text','checked','collapsed','order'],
 'affine:code':['text','language','wrap','caption'],'affine:divider':[],'affine:database':['views','title','cells','columns']
};
const safeProps=(value:unknown,depth=0):boolean=>{
 if(depth>64)return false;
 if(Array.isArray(value))return value.every(v=>safeProps(v,depth+1));
 if(value===null||typeof value!=='object')return true;
 return Object.entries(value).every(([key,v])=>{
  if(['__proto__','constructor','prototype'].includes(key))return false;
  if(['url','href','src','link'].includes(key)&&typeof v==='string'&&(!/^(https?:\/\/|mailto:)/i.test(v)||/[\u0000-\u001f]/.test(v)))return false;
  return safeProps(v,depth+1);
 });
};
function validBlocks(blocks:NativeBlock[],depth=0,ids=new Set<string>(),assets:NoteAssets={}):boolean{
 if(depth>64||!Array.isArray(blocks))return false;
 return blocks.every(b=>{
  const keys=propKeys[b?.flavour];
  if(!keys||b.type!=='block'||typeof b.id!=='string'||!b.id||b.id.length>128||ids.has(b.id)||ids.size>=100000||b.version!==(b.flavour==='affine:database'?3:1)||!b.props||typeof b.props!=='object'||Object.keys(b.props).some(k=>!keys.includes(k))||!safeProps(b.props))return false;
  if(b.flavour==='affine:image'&&(typeof b.props.sourceId!=='string'||!Object.hasOwn(assets,b.props.sourceId)))return false;
  if(b.flavour==='affine:database'){
   const views=b.props.views as {mode?:string}[],columns=b.props.columns as {type?:string}[];
   if(!Array.isArray(views)||views.some(v=>v.mode!=='table')||!Array.isArray(columns)||columns.some(c=>!['title','rich-text'].includes(c.type??'')))return false;
  }
  ids.add(b.id);return validBlocks(b.children,depth+1,ids,assets);
 });
}
function readRich(raw:string,markdown:string):RichDoc {
 if(new TextEncoder().encode(raw).length>64*1024*1024)throw Error('结构超限');
 const r=JSON.parse(raw) as RichDoc;
 if(r.markdown!==markdown||typeof r.original!=='string'||(r.version===1?Object.keys(r).length!==4||!validBlocks(r.blocks):r.version!==2||Object.keys(r).length!==6||!isValidAssets(r.assets)||!isValidInkBlocks(r.inkBlocks)||!validBlocks(r.blocks,0,new Set(),r.assets)))throw Error('结构与正文不一致');
 return r;
}
function getBlocks(doc:Doc):NativeBlock[]{
 const job=new Job({collection:doc.collection});
 const note=doc.getBlocksByFlavour('affine:note')[0].model;
 return note.children.map(c=>{const b=job.blockToSnapshot(c);if(!b)throw Error('结构快照失败');return b});
}
const signature=(blocks:NativeBlock[]):string=>JSON.stringify(blocks.map(({flavour,props,children})=>({flavour,props,children:JSON.parse(signature(children))})));
async function makeDoc(raw:string,blocks?:NativeBlock[],assets:NoteAssets={}){

 const {doc,init}=createEmptyDoc();init();
 const note=doc.getBlocksByFlavour('affine:note')[0],p=doc.getBlocksByFlavour('affine:paragraph')[0];
 if(p)doc.deleteBlock(p.model);
 const job=new Job({collection:doc.collection});
 // No asset manager supplied: image adapter cannot fetch remote image URLs.
 for(const [id,asset] of Object.entries(assets)){if(await doc.blobSync.set(assetToBlob(asset))!==id)throw Error('图片数据不匹配');}
 if(blocks){if(!validBlocks(blocks,0,new Set(),assets))throw Error('不支持的结构');for(const block of blocks)await job.snapshotToBlock(block,doc,note.id);}
 else{const adapter=new MarkdownAdapter(job), snap=await adapter.toSliceSnapshot({file:raw,workspaceId:doc.collection.id,pageId:doc.id});
 if(!snap)throw Error('无法读取正文');
 for(const block of snap.content.flatMap(x=>x.children))await job.snapshotToBlock(block,doc,note.id);}
 if(!doc.getBlocksByFlavour('affine:paragraph').length&&!doc.getBlocksByFlavour('affine:list').length)doc.addBlock('affine:paragraph',{},note.id);
 return doc;
}
const mediaProjection=(raw:string)=>raw.replace(/!\[([^\]\n]*)\]\(assets\/([A-Za-z0-9_-]{43}=\.(?:png|jpeg|webp|gif))(?: "[^"\n]*")?\)/g,(match)=>'VIRGOMEDIA'+Array.from(match,c=>c.codePointAt(0)!.toString(16).padStart(6,'0')).join(''));
const surface=(doc:Doc)=>doc.getBlocksByFlavour('affine:surface')[0].model as unknown as {elementModels:{id:string}[];addElement:(p:object)=>string;deleteElement:(id:string)=>void};
const clone=(s:Stroke[])=>s.map(t=>({...t,points:t.points.map(p=>[...p] as Point)}));
const highlight='rgba(245,165,36,0.45)';
export function BlockSuiteNote(props:Props){
 const latest=React.useRef(props);latest.current=props;
 const stage=React.useRef<HTMLDivElement>(null);
 const overlay=React.useRef<HTMLDivElement>(null);
 const docRef=React.useRef<Doc|null>(null);
 const editorRef=React.useRef<PageEditor|EdgelessEditor|null>(null);
 const [ready,setReady]=React.useState(false);
 const [failed,setFailed]=React.useState('');
 const [dock,setDock]=React.useState<HTMLElement|null>(null);
 const [activeFormats,setActiveFormats]=React.useState<NoteToolId[]>([]);
 const assets=React.useRef<NoteAssets>({}),inkBlocks=React.useRef<NoteInkBlocks>({});
 const mediaId=React.useRef<string|null>(null),mediaDirty=React.useRef(false),focusAfter=React.useRef<string|null>(null),mediaExport=React.useRef<Promise<void>>(Promise.resolve());
 const pickedBlock=React.useRef<string|null>(null),openingInk=React.useRef(false);
 const inkSession=React.useRef<{id:string; original:Stroke[]; created:boolean; insertedTail:string|null; anchor:string|null}|null>(null);
 const imageInput=React.useRef<HTMLInputElement>(null),imageAnchor=React.useRef<string|null>(null);
 const markPending=()=>{const r=refs.current;r.pending=true;r.version++;clearTimeout(r.timer);r.timer=setTimeout(()=>void flush(),200);};
 const renderInk=async(s:Stroke[])=>{
  const height=Math.max(365,Math.min(4096,Math.ceil(Math.max(0,...s.flatMap(t=>t.points.map(p=>p[1]+t.width+16))))));
  const canvas=document.createElement('canvas');canvas.width=800;canvas.height=height;
  const ctx=canvas.getContext('2d')!;ctx.fillStyle='#fff';ctx.fillRect(0,0,800,height);
  for(const stroke of s){ctx.strokeStyle=stroke.tool==='highlight'?'rgba(245,165,36,.45)':'#25233a';ctx.lineWidth=stroke.width;ctx.lineCap='round';ctx.lineJoin='round';ctx.beginPath();ctx.moveTo(...stroke.points[0]);for(const p of stroke.points.slice(1))ctx.lineTo(...p);ctx.stroke();}
  return {blob:await new Promise<Blob>((resolve,reject)=>canvas.toBlob(b=>b?resolve(b):reject(Error('笔迹预览失败')),'image/png')),height};
 };
 const focusParagraph=async(id:string)=>{
  const ed=editorRef.current;if(!(ed instanceof PageEditor))return;
  await waitFrame();await waitFrame();
  stage.current?.querySelector<HTMLElement>('[data-block-id="'+CSS.escape(id)+'"] [contenteditable=true]')?.focus();
  ed.std.selection.setGroup('note',[ed.std.selection.create('text',{from:{blockId:id,index:0,length:0},to:null})]);
 };
 const insertImage=async(blob:Blob,w:number,h:number,ink=false)=>{
  const doc=docRef.current;if(!doc||latest.current.readOnly)return;
  const asset=await blobToAsset(blob),sourceId=await doc.blobSync.set(assetToBlob(asset));
  const nextAssets={...assets.current,[sourceId]:asset};if(!isValidAssets(nextAssets))throw Error('图片总量超出限制');
  assets.current=nextAssets;
  const note=doc.getBlocksByFlavour('affine:note')[0].model;
  let selected=imageAnchor.current?doc.getBlockById(imageAnchor.current):null;
  while(selected&&doc.getParent(selected)?.id!==note.id)selected=doc.getParent(selected);
  const index=selected?note.children.indexOf(selected)+1:note.children.length;
  const id=doc.addBlock('affine:image',{sourceId,width:w,height:h,caption:ink?'手写':''},note,index);
  const next=note.children[index+1];
  const tail=next?.flavour==='affine:paragraph'?null:doc.addBlock('affine:paragraph',{},note,index+1);
  focusAfter.current=tail??next.id;
  if(ink){inkSession.current={id,original:[],created:true,insertedTail:tail,anchor:selected?.id??null};inkBlocks.current={...inkBlocks.current,[id]:[]};mediaId.current=id;setHistory([]);setRedo([]);}
  markPending();
  if(ink)latest.current.onModeChange('pen');else await focusParagraph(focusAfter.current!);
 };
 const flushMedia=()=>{mediaExport.current=mediaExport.current.catch(()=>{}).then(async()=>{
  const id=mediaId.current,doc=docRef.current;if(!mediaDirty.current||!id||!doc)return;
  const vector=inkBlocks.current[id]??[];const {blob,height}=await renderInk(vector);const asset=await blobToAsset(blob),sourceId=await doc.blobSync.set(assetToBlob(asset));
  const model=doc.getBlockById(id);if(!model)throw Error('手写块不存在');
  assets.current={...assets.current,[sourceId]:asset};doc.updateBlock(model,{sourceId,width:800,height});
  mediaDirty.current=inkBlocks.current[id]!==vector;markPending();if(!mediaDirty.current){clearTimeout(refs.current.timer);refs.current.timer=undefined;}
 });return mediaExport.current;};
 React.useEffect(()=>{
  const shell=stage.current?.closest('.capture-writing');
  const inspect=()=>setDock(window.innerWidth>=901&&shell?.getAttribute('data-list-collapsed')==='true'?shell.querySelector<HTMLElement>('[data-note-format-dock]'):null);
  const observer=new MutationObserver(inspect);if(shell)observer.observe(shell,{attributes:true,attributeFilter:['data-list-collapsed']});
  window.addEventListener('resize',inspect);inspect();return()=>{observer.disconnect();window.removeEventListener('resize',inspect)};
 },[]);
 const editInk=(id:string)=>{
  const doc=docRef.current,model=doc?.getBlockById(id);
  if(!doc||!model||!Object.hasOwn(inkBlocks.current,id)||latest.current.readOnly)return;
  const next=doc.getNext(model),parent=doc.getParent(model)!;
  const tail=next?.flavour==='affine:paragraph'?null:doc.addBlock('affine:paragraph',{},parent,parent.children.indexOf(model)+1);
  if(tail)markPending();
  focusAfter.current=tail??next!.id;
  inkSession.current={id,original:clone(inkBlocks.current[id]),created:false,insertedTail:tail,anchor:null};
  mediaId.current=id;strokes.current=inkBlocks.current[id];setHistory([]);setRedo([]);latest.current.onModeChange('pen');
 };
 const selectedId=()=>{
  const ed=editorRef.current;
  if(!(ed instanceof PageEditor))return null;
  return pickedBlock.current??ed.std.selection.find('block')?.blockId??ed.std.selection.find('text')?.from.blockId??null;
 };
 const beginInk=()=>{
  if(latest.current.readOnly||openingInk.current||!(editorRef.current instanceof PageEditor))return;
  const id=selectedId();if(id&&Object.hasOwn(inkBlocks.current,id)){editInk(id);return;}
  imageAnchor.current=id;openingInk.current=true;
  void renderInk([]).then(({blob,height})=>insertImage(blob,800,height,true)).catch(e=>latest.current.onIssue(String(e.message))).finally(()=>{openingInk.current=false;});
 };
 const discardInkSession=async()=>{
  const session=inkSession.current,doc=docRef.current;
  if(!session||!doc)return;
  await mediaExport.current.catch(()=>{});
  const block=doc.getBlockById(session.id);
  if(!block)return;
  if(session.created){
   mediaDirty.current=false;doc.deleteBlock(block);
   const next={...inkBlocks.current};delete next[session.id];inkBlocks.current=next;
  } else if(JSON.stringify(inkBlocks.current[session.id])!==JSON.stringify(session.original)){
   inkBlocks.current={...inkBlocks.current,[session.id]:clone(session.original)};mediaDirty.current=true;
   await flushMedia();
  }
  const tail=session.insertedTail?doc.getBlockById(session.insertedTail):null;
  if(tail&&tail.flavour==='affine:paragraph'&&!(tail as unknown as {text?:{length:number}}).text?.length&&!tail.children.length)doc.deleteBlock(tail);
  focusAfter.current=session.anchor;inkSession.current=null;markPending();latest.current.onModeChange('write');
 };
 const nativeAction=(id:NoteToolId)=>{
  const ed=editorRef.current;if(!(ed instanceof PageEditor)||latest.current.readOnly)return;
  const chain=ed.std.command.chain();
  if(id==='image'||id==='ink'){
   imageAnchor.current=selectedId();
   if(id==='image')imageInput.current?.click();
   else beginInk();
   return;
  }
  switch(id){
   case 'h1':case 'h2':case 'h3':chain.updateBlockType({flavour:'affine:paragraph',props:{type:id}}).run();break;
   case 'bold':chain.toggleBold().run();break;
   case 'italic':chain.toggleItalic().run();break;
   case 'underline':chain.toggleUnderline().run();break;
   case 'strike':chain.toggleStrike().run();break;
   case 'inline-code':chain.toggleCode().run();break;
   case 'bullets':case 'numbered':case 'task':chain.updateBlockType({flavour:'affine:list',props:{type:id==='bullets'?'bulleted':id==='task'?'todo':'numbered'}}).run();break;
   case 'quote':chain.updateBlockType({flavour:'affine:paragraph',props:{type:'quote'}}).run();break;
   case 'code':chain.updateBlockType({flavour:'affine:code',props:{}}).run();break;
   case 'divider':chain.updateBlockType({flavour:'affine:divider',props:{}}).run();break;
   case 'link':chain.toggleLink().run();break;
   case 'undo':docRef.current?.undo();break;
   case 'redo':docRef.current?.redo();break;
   default:return;
  }
  queue();
 };
 const supportedIds:NoteToolId[]=['h1','h2','h3','bold','italic','underline','strike','inline-code','bullets','numbered','task','quote','code','divider','link','image','ink','undo','redo'];
 const [showInkOptions,setShowInkOptions]=React.useState(false);
 const [tool,setTool]=React.useState<'pen'|'highlight'|'eraser'|'pan'>('pen');
 const [width,setWidth]=React.useState(3.2),[highlightWidth,setHighlightWidth]=React.useState(13),[size,setSize]=React.useState(24);
 const [touch,setTouch]=React.useState(false),[zoom,setZoom]=React.useState(1);
 const [history,setHistory]=React.useState<Stroke[][]>([]),[redo,setRedo]=React.useState<Stroke[][]>([]);
 const strokes=React.useRef(props.strokes);strokes.current=mediaId.current?inkBlocks.current[mediaId.current]??[]:props.strokes;
 type Active={id:number;tool:typeof tool;start:Point;last:Point;before:Stroke[];current:Stroke[];stroke?:Stroke;prevClient:Point};
 const active=React.useRef<Active|null>(null);
 const refs=React.useRef({raw:props.source,canonical:'',projection:'',original:props.source,signature:'',inkSignature:'{}',pending:false,blocked:false,version:0,exporting:Promise.resolve(true),timer:undefined as ReturnType<typeof setTimeout>|undefined,disposed:false});
 const getGfx=()=>editorRef.current instanceof EdgelessEditor?editorRef.current.std?.get(GfxControllerIdentifier):undefined;
 const paint=(s:Stroke[])=>{
  const doc=docRef.current;if(!doc)return;
  const model=surface(doc);
  // Use real BlockSuite surface brush models and native renderer, not a second SVG/canvas editor.
  for(const e of [...model.elementModels])model.deleteElement(e.id);
  for(const stroke of s)model.addElement({type:'brush',points:stroke.points.map(p=>[...p]),lineWidth:stroke.width,color:stroke.tool==='highlight'?highlight:{light:'#25233a',dark:'#eeeaf7'}});
 };
 const flush=async()=>{
  if(mediaDirty.current){try{await flushMedia();if(mediaDirty.current)return false;}catch(e){latest.current.onIssue(String(e));return false;}}
  const r=refs.current;clearTimeout(r.timer);r.timer=undefined;
  if(!r.pending)return Promise.resolve(!r.blocked);
  const v=r.version;
  r.exporting=r.exporting.then(async()=>{
   if(!r.pending||r.disposed||!docRef.current)return !r.blocked;
   const next=await exportDoc(docRef.current);
   const blocks=getBlocks(docRef.current), sig=signature(blocks);
   const used=new Set<string>(),usedIds=new Set<string>();
   const visit=(list:NativeBlock[])=>list.forEach(b=>{if(b.flavour==='affine:image'){used.add(String(b.props.sourceId));usedIds.add(b.id);}visit(b.children);});visit(blocks);
   const saveAssets=Object.fromEntries(Object.entries(assets.current).filter(([id])=>used.has(id))),saveInks=Object.fromEntries(Object.entries(inkBlocks.current).filter(([id])=>usedIds.has(id)));
   const pack=(markdown:string):RichDoc=>used.size?{version:2,markdown,original:r.original,blocks,assets:saveAssets,inkBlocks:saveInks}:{version:1,markdown,original:r.original,blocks};
   const recovery=JSON.stringify(pack(next));
   if(sig===r.signature&&JSON.stringify(saveInks)===r.inkSignature){if(r.version===v){r.pending=false;r.blocked=false;latest.current.onIssue('');latest.current.onMediaPending(false);}return true;}
   if(!validBlocks(blocks,0,new Set(),saveAssets)||!isValidAssets(saveAssets)||!isValidInkBlocks(saveInks)){r.blocked=true;latest.current.onIssue('此格式暂不支持保存，原文仍保留。',next,recovery);return false;}
   // Native snapshot is the edited document authority. Verify the exact structure
   // survives a fresh collection; Markdown comparison is only a semantic projection.
   const checkNative=await makeDoc('',blocks,saveAssets);
   let nativeCanonical:string,projection:string;
   try{
    nativeCanonical=await exportDoc(checkNative);
    if(signature(getBlocks(checkNative))!==sig||nativeCanonical!==next)throw Error('结构恢复不一致');
    // Remove only native empty paragraphs from the independent projection. Never
    // trim source text, collapse code whitespace or normalize arbitrary rich blocks.
    for(const p of checkNative.getBlocksByFlavour('affine:paragraph')){
      const m=p.model as unknown as {text?:{length:number};type?:string;children:unknown[]};
      if(m.text?.length===0&&m.type==='text'&&!m.children.length)checkNative.deleteBlock(p.model);
    }
    projection=await exportDoc(checkNative);
   }finally{checkNative.collection.dispose();}
   const candidates=[preserveMarkdownEdit(r.raw,r.canonical,next),preserveMarkdownAppend(r.raw,r.canonical,next),
      preserveMarkdownEdit(r.raw,r.projection,projection),preserveMarkdownAppend(r.raw,r.projection,projection)].filter((x):x is string=>x!==null);
   // Only if prior source is already a lossless canonical projection may the full
   // projection be used; original source is retained separately in the same revision.
   if(r.raw===r.projection||r.raw+'\n'===r.projection)candidates.push(next);
   let candidate:string|undefined, normalizedMedia:string|undefined;
   if(used.size){const check=await makeDoc(mediaProjection(projection));try{normalizedMedia=await exportDoc(check);}finally{check.collection.dispose();}}
   for(const option of new Set(candidates)){
    const check=await makeDoc(mediaProjection(option));let canonical:string;
    try{canonical=await exportDoc(check);}finally{check.collection.dispose();}
    if(used.size?canonical===normalizedMedia:canonical===next||canonical===projection){candidate=option;break;}
   }
   if(candidate===undefined){r.blocked=true;latest.current.onIssue('此格式暂不支持无损转换，原文仍保留。',next,recovery);return false;}
   if(r.disposed||r.version!==v)return false;
   const rich=JSON.stringify(pack(candidate));
   if(new TextEncoder().encode(rich).length>64*1024*1024){r.blocked=true;latest.current.onIssue('随记结构过大，原文仍保留。',next,recovery);return false;}
   r.raw=candidate;r.canonical=next;r.projection=projection;r.signature=sig;r.inkSignature=JSON.stringify(saveInks);r.pending=false;r.blocked=false;latest.current.onIssue('');latest.current.onText(candidate,rich);latest.current.onMediaPending(false);return true;
  }).catch(async()=>{r.blocked=true;let draft:string|undefined,structure:string|undefined;try{if(docRef.current){draft=await exportDoc(docRef.current);structure=JSON.stringify({version:1,markdown:draft,original:r.original,blocks:getBlocks(docRef.current)});}}catch{/* editor remains mounted */}latest.current.onIssue('无法验证编辑稿，原文仍保留。',draft,structure);return false;});
  return r.exporting;
 };
 const queue=()=>{
  if(latest.current.mode!=='write'||latest.current.readOnly||!docRef.current)return;
  const r=refs.current;r.pending=true;r.version++;clearTimeout(r.timer);r.timer=setTimeout(()=>void flush(),200);
 };
 React.useEffect(()=>{
  let stopped=false,subscription:{dispose:()=>void}|undefined;refs.current.disposed=false;
  const media=matchMedia('(prefers-color-scheme: dark)');
  // Register BlockSuite’s observer before the first theme mutation; it does not read the initial attribute.
  getThemeObserver();
  const theme=()=>{document.documentElement.dataset.theme=media.matches?'dark':'light';};theme();media.addEventListener('change',theme);
  void(async()=>{
   const rich=latest.current.richSource?readRich(latest.current.richSource,latest.current.source):null;
   if(rich?.version===2){assets.current=rich.assets;inkBlocks.current=rich.inkBlocks;}
   const doc=await makeDoc(latest.current.source,rich?.blocks,assets.current);if(stopped){doc.collection.dispose();return;}
   docRef.current=doc;refs.current.raw=latest.current.source;refs.current.canonical=await exportDoc(doc);refs.current.signature=signature(getBlocks(doc));refs.current.original=rich?.original??latest.current.source;refs.current.inkSignature=JSON.stringify(inkBlocks.current);
   if(rich&&refs.current.signature!==signature(rich.blocks))throw Error('结构恢复不一致');
   const projected=await makeDoc(mediaProjection(latest.current.source));try{refs.current.projection=rich?.version===2?await exportDoc(doc):await exportDoc(projected);}finally{projected.collection.dispose();}
   if(stopped){doc.collection.dispose();return;}
   subscription=doc.slots.blockUpdated.on(e=>{if(e.flavour!=='affine:surface')queue()});
   setReady(true);
  })().catch(()=>{if(!stopped)setFailed('正文无法打开，原文未修改。');});
  const api:EditorApi={beginInk,flush,dirty:()=>mediaDirty.current||refs.current.pending||refs.current.blocked,dispose:()=>{stopped=true;}};
  props.apiRef.current=api;props.onApi(api);
  return()=>{stopped=true;media.removeEventListener('change',theme);subscription?.dispose();clearTimeout(refs.current.timer);refs.current.disposed=true;editorRef.current?.remove();docRef.current?.collection.dispose();docRef.current=null;if(props.apiRef.current===api){props.apiRef.current=null;props.onApi(null);}};
 },[]);
 React.useEffect(()=>{
  if(!ready||!docRef.current||!stage.current)return;
  let cancelled=false,selectionSub:{dispose:()=>void}|undefined;const doc=docRef.current;
  const ed=props.mode==='pen'?new EdgelessEditor():new PageEditor();
  ed.doc=props.mode==='read'||props.readOnly?doc.collection.getDoc(doc.id,{readonly:true})!:doc;
  stage.current.replaceChildren(ed);editorRef.current=ed;
  void(async()=>{await ed.updateComplete;await waitFrame();await waitFrame();if(cancelled)return;
   if(ed instanceof PageEditor&&props.mode==='write'){
    if(focusAfter.current){const id=focusAfter.current;focusAfter.current=null;void focusParagraph(id);}
    mediaId.current=null;pickedBlock.current=null;inkSession.current=null;
    selectionSub=ed.std.selection.slots.changed.on(()=>{
     const text=ed.std.selection.find('text');
     const model=text?doc.getBlockById(text.from.blockId):null;
     const type=(model as unknown as {type?:string}|null)?.type;
     const selectionIds:NoteToolId[]=[];
     const formats:Record<string,NoteToolId>={h1:'h1',h2:'h2',h3:'h3',quote:'quote',bulleted:'bullets',numbered:'numbered',todo:'task'};
     if(type&&formats[type])selectionIds.push(formats[type]);
     setActiveFormats(selectionIds);
    });
   }
   if(props.mode==='pen'){
    const gfx=getGfx();if(!gfx)return;
    const z=Math.min(1.8,Math.max(.25,Math.min((stage.current!.clientWidth-25)/800,(stage.current!.clientHeight-25)/365)));
    const visibleHalf=stage.current!.clientHeight/(2*z);
    const maxY=mediaId.current?4096:365;
    const half=Math.min(maxY/2,visibleHalf);
    const center=Math.max(half,Math.min(maxY-half,Math.max(0,...strokes.current.flatMap(s=>s.points.map(p=>p[1])))-90));
    gfx.viewport.setViewport(z,[400,center],false);setZoom(z);paint(strokes.current);
   }
  })().catch(()=>{if(!cancelled)setFailed('编辑器初始化失败。');});
  return()=>{cancelled=true;selectionSub?.dispose();ed.remove();};
 },[ready,props.mode,props.readOnly]);
 React.useEffect(()=>{if(ready&&props.mode==='pen'&&editorRef.current instanceof EdgelessEditor&&!active.current){try{paint(strokes.current);}catch{/* initialization paints after ready */}}},[props.strokes,props.mode,ready]);
 React.useEffect(()=>{
  if(props.mode==='pen'||!ready||!stage.current)return;
  const host=stage.current;
  const enhance=()=>{
   for(const element of host.querySelectorAll<HTMLElement>('affine-image[data-block-id]')){
    const id=element.getAttribute('data-block-id')!;
    if(!Object.hasOwn(inkBlocks.current,id))continue;
    element.dataset.virgoInkBlock='true';
    if(props.mode!=='write'||element.querySelector('.bs-continue-ink'))continue;
    const btn=document.createElement('button');btn.type='button';btn.className='bs-continue-ink';btn.textContent='继续手写';
    btn.addEventListener('click',e=>{e.stopPropagation();editInk(id);});
    element.append(btn);
   }
  };
  const observer=new MutationObserver(enhance);observer.observe(host,{childList:true,subtree:true});enhance();return()=>observer.disconnect();
 },[props.mode,ready]);
 const getPoint=(e:React.PointerEvent):Point|null=>{
  const v=getGfx()?.viewport;if(!v)return null;
  const p=v.toModelCoordFromClientCoord([e.clientX,e.clientY]);
  return [Math.max(0,Math.min(800,Math.round(p[0]*100)/100)),Math.max(0,Math.min(mediaId.current?4096:365,Math.round(p[1]*100)/100))];
 };
 const applyInk=(next:Stroke[])=>{const id=mediaId.current;if(id){inkBlocks.current={...inkBlocks.current,[id]:next};mediaDirty.current=true;strokes.current=next;latest.current.onMediaPending(true);markPending();return true;}return latest.current.onInk(next);};
 const commit=(before:Stroke[],next:Stroke[])=>{
  if(JSON.stringify(before)===JSON.stringify(next)){paint(before);return;}
  if(validInk(next,mediaId.current?4096:365)&&applyInk(next)){setHistory(h=>[...h.slice(-29),before]);setRedo([]);strokes.current=next;paint(next);}else paint(before);
 };
 const pointerDown=(e:React.PointerEvent<HTMLDivElement>)=>{
  if(active.current||props.readOnly||e.button!==0)return;
  const actual=e.pointerType==='touch'&&!touch?'pan':tool;
  const p=getPoint(e);if(!p)return;e.preventDefault();e.currentTarget.setPointerCapture(e.pointerId);
  const before=clone(strokes.current);const a={id:e.pointerId,tool:actual,start:p,last:p,before,current:before.slice(),prevClient:[e.clientX,e.clientY] as Point} as Active;
  if(actual==='pen'||actual==='highlight'){a.stroke={tool:actual,width:actual==='pen'?width:highlightWidth,points:[p,p]};a.current=[...before,a.stroke];}
  else if(actual==='eraser')a.current=sweepErase(before,p,p,size/zoom);
  active.current=a;
  if(actual!=='pan')paint(a.current);
 };
 const pointerMove=(e:React.PointerEvent<HTMLDivElement>)=>{
  const a=active.current;if(!a||a.id!==e.pointerId)return;e.preventDefault();
  if(a.tool==='pan'){const v=getGfx()?.viewport;if(v){v.setCenter(v.centerX-(e.clientX-a.prevClient[0])/v.zoom,v.centerY-(e.clientY-a.prevClient[1])/v.zoom);a.prevClient=[e.clientX,e.clientY];}return;}
  const p=getPoint(e);if(!p)return;
  if(a.stroke&&a.stroke.points.length<1024){a.stroke.points.push(p);a.current=[...a.before,a.stroke];}
  else if(a.tool==='eraser')a.current=sweepErase(a.current,a.last,p,size/zoom);
  a.last=p;if(validInk(a.current,mediaId.current?4096:365))paint(a.current);
 };
 const pointerUp=(e:React.PointerEvent<HTMLDivElement>)=>{const a=active.current;if(!a||a.id!==e.pointerId)return;active.current=null;if(a.tool!=='pan')commit(a.before,a.current);};
 const cancel=()=>{const a=active.current;active.current=null;if(a&&a.tool!=='pan')paint(a.before);};
 const changeZoom=(delta:number)=>{const v=getGfx()?.viewport;if(v){const z=Math.max(.3,Math.min(3,v.zoom+delta));v.setZoom(z);setZoom(z);}};
 return <div className={'bs-note bs-note--'+props.mode}>
 <input style={{display:"none"}} type="file" ref={imageInput} accept="image/png,image/jpeg,image/webp,image/gif" onChange={e=>{const f=e.target.files?.[0];e.target.value='';if(!f)return;void(async()=>{const b=new Blob([f],{type:f.type});const image=await createImageBitmap(b);try{await insertImage(b,image.width,image.height);}finally{image.close();}})().catch(e=>latest.current.onIssue(String(e.message)));}}/>
 {failed?<p role="alert">{failed}</p>:null}
 {props.mode==='write'&&ready&&(dock?createPortal(<NoteFormatToolbar onAction={nativeAction} disabled={props.readOnly} orientation="vertical" supportedIds={supportedIds} activeIds={activeFormats}/>,dock):<div className="bs-format-slot"><NoteFormatToolbar onAction={nativeAction} disabled={props.readOnly} orientation="auto" supportedIds={supportedIds} activeIds={activeFormats}/></div>)}
 {props.mode==='pen'&&<div className="note-format bs-ink-tools" data-options={showInkOptions}>
 {(['pen','highlight','eraser','pan'] as const).map((t,i)=><button type="button" key={t} aria-pressed={tool===t} disabled={props.readOnly} onClick={()=>setTool(t)} aria-label={['笔','荧光笔','橡皮','平移'][i]} title={['笔','荧光笔','橡皮','平移'][i]} className="bs-ink-tool"><Icon name={(['pen','highlighter','eraser','hand'] as const)[i]}/><span>{['笔','荧光笔','橡皮','平移'][i]}</span></button>)}
 <button type="button" className="bs-ink-options" aria-label="手写工具选项" aria-expanded={showInkOptions} onClick={()=>setShowInkOptions(open=>!open)} title="笔宽与画布选项"><i className={tool==='eraser'?'bs-size-square':'bs-size-dot'} style={{width:Math.min(20,tool==='eraser'?size/2:tool==='highlight'?highlightWidth:width),height:Math.min(20,tool==='eraser'?size/2:tool==='highlight'?highlightWidth:width)}}/><span>{Math.round(tool==='eraser'?size:tool==='highlight'?highlightWidth:width)}px</span></button>
 <label className="bs-size">{tool==='eraser'?'橡皮':tool==='highlight'?'笔宽':'笔宽'} <input aria-label={tool==='eraser'?'橡皮尺寸':'笔宽'} type="range" min={tool==='eraser'?8:1} max={tool==='eraser'?80:32} step={1} value={tool==='eraser'?size:tool==='highlight'?highlightWidth:width} onChange={e=>{const n=+e.target.value;tool==='eraser'?setSize(n):tool==='highlight'?setHighlightWidth(n):setWidth(n);}}/><span>{Math.round(tool==='eraser'?size:tool==='highlight'?highlightWidth:width)}px</span><i className={tool==='eraser'?'bs-size-square':'bs-size-dot'} style={{width:Math.min(30,tool==='eraser'?size/2:tool==='highlight'?highlightWidth:width),height:Math.min(30,tool==='eraser'?size/2:tool==='highlight'?highlightWidth:width),background:tool==='highlight'?highlight:undefined}}/></label>
 <button type="button" disabled={!history.length||props.readOnly} onClick={()=>{const next=history.at(-1)!,previous=clone(strokes.current);if(applyInk(next)){setRedo(r=>[...r,previous]);setHistory(h=>h.slice(0,-1));paint(next);}}}>撤销</button>
 <button type="button" disabled={!redo.length||props.readOnly} onClick={()=>{const next=redo.at(-1)!,previous=clone(strokes.current);if(applyInk(next)){setHistory(h=>[...h,previous]);setRedo(r=>r.slice(0,-1));paint(next);}}}>重做</button>
 <button type="button" aria-pressed={touch} onClick={()=>setTouch(t=>!t)}>手指绘制：{touch?'开':'关'}</button>
 <button type="button" aria-label="缩小" onClick={()=>changeZoom(-.15)}>−</button><span>{Math.round(zoom*100)}%</span><button type="button" aria-label="放大" onClick={()=>changeZoom(.15)}>＋</button>
 {inkSession.current&&<button type="button" aria-label="取消本次手写" onClick={()=>void discardInkSession().catch(e=>latest.current.onIssue(String(e)))}>取消本次</button>}
 <button type="button" className="bs-return-edit" aria-label="返回编辑" onClick={()=>props.onModeChange('write')}><Icon name="pen"/><span>返回编辑</span></button>
 </div>}
 <div className="bs-stage-frame"><div className="bs-stage" ref={stage} onPointerDownCapture={e=>{
  if(props.mode==='pen')return;
  const target=e.nativeEvent.composedPath().find((el):el is HTMLElement=>el instanceof HTMLElement&&el.hasAttribute('data-block-id'));
  pickedBlock.current=target?.dataset.blockId??null;
 }} onKeyDownCapture={()=>{pickedBlock.current=null;}} onInput={queue} onPaste={e=>{if(props.mode==='write'){const plain=e.clipboardData.getData('text/plain');if(plain){e.preventDefault();document.execCommand('insertText',false,plain);queue();}}}}/>
 {props.mode==='pen'&&ready&&<div ref={overlay} className="bs-ink-input" aria-label="随记手写页" onPointerDown={pointerDown} onPointerMove={pointerMove} onPointerUp={pointerUp} onPointerCancel={cancel} onLostPointerCapture={cancel}/>}
 {!ready&&!failed&&<p className="bs-loading" role="status">正在打开随记…</p>}</div>
 </div>;
}
