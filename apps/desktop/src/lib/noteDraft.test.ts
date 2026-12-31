import {test} from 'node:test';
import assert from 'node:assert/strict';
import {NoteDraft, NOTE_MAX_BYTES} from './noteDraft.ts';
const delay=(ms:number)=>new Promise(resolve=>setTimeout(resolve,ms));
test('500ms debounce persists only last raw value with original expected body',async()=>{
 const calls:string[][]=[];const note=new NoteDraft('old',async(t,e)=>{calls.push([t,e]);return true;});
 note.edit('a');note.edit('\n  # last\n\n  ');await delay(250);assert.equal(calls.length,0);await delay(350);
 assert.deepEqual(calls,[['\n  # last\n\n  ','old']]);assert.equal(note.snapshot().status,'saved');
});
test('flush serializes edits, no stale success clobber',async()=>{
 let release!:()=>void;const gate=new Promise<void>(r=>release=r);const calls:string[][]=[];let active=0,max=0;
 const note=new NoteDraft('old',async(t,e)=>{calls.push([t,e]);max=Math.max(max,++active);if(t==='first')await gate;active--;return true;});
 note.edit('first');const p=note.flush();await delay(0);note.edit('latest');assert.equal(note.snapshot().status,'saving');const q=note.flush();release();assert.equal(await p,true);assert.equal(await q,true);
 assert.deepEqual(calls,[['first','old'],['latest','first']]);assert.equal(max,1);assert.equal(note.snapshot().text,'latest');assert.equal(note.snapshot().status,'saved');
});
test('failed save retains draft and explicit retry survives with same expected body',async()=>{
 let fail=true;const calls:string[][]=[];const note=new NoteDraft('old',async(t,e)=>{calls.push([t,e]);return !fail;});
 note.edit('raw\n\n');assert.equal(await note.flush(),false);note.acceptServer('stale');assert.equal(note.snapshot().text,'raw\n\n');assert.equal(note.snapshot().status,'error');fail=false;assert.equal(await note.flush(),true);assert.deepEqual(calls,[['raw\n\n','old'],['raw\n\n','old']]);
});
test('blank or too-large drafts reject without persist; explicit server reload resets',async()=>{
 let count=0;const note=new NoteDraft('old',async()=>{count++;return true;});
 note.edit('  ');assert.equal(await note.flush(),false);note.edit('x'.repeat(NOTE_MAX_BYTES+1));assert.equal(await note.flush(),false);assert.equal(count,0);note.replaceWithServer('server');assert.equal(note.snapshot().text,'server');assert.equal(note.snapshot().status,'saved');
});

test('rich-only edits participate in CAS and stale failure retains structure',async()=>{
 const calls:unknown[]=[];let fail=true;
 const n=new NoteDraft('same',async(t,e,r)=>{calls.push([t,e,r]);return !fail});
 n.acceptRich('v1');n.edit('same','v2');assert(n.dirty);assert.equal(await n.flush(),false);
 assert.equal(n.snapshot().rich,'v2');assert.equal(n.snapshot().text,'same');
 fail=false;assert.equal(await n.flush(),true);n.edit('same','v3');assert.equal(await n.flush(),true);
 assert.deepEqual(calls,[['same','same',{rich:'v2',expectedRich:'v1'}],['same','same',{rich:'v2',expectedRich:'v1'}],['same','same',{rich:'v3',expectedRich:'v2'}]]);
});
