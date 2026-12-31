import test from 'node:test';
import assert from 'node:assert/strict';
import { createNoteToolPlans, parseNoteToolPlans, moveNoteTool, removeNoteToolPlan } from './noteToolPlans.ts';

test('four independent initial plans and valid default survive roundtrip', () => {
  const initial = createNoteToolPlans();
  assert.equal(initial.plans.length, 4);
  assert.deepEqual(parseNoteToolPlans(JSON.stringify(initial)), initial);
  initial.plans[0].enabled.length = 0;
  assert.ok(initial.plans[1].enabled.length > 0);
  assert.ok(createNoteToolPlans().plans[0].enabled.length > 0);
});
test('malformed storage recovers and never accepts duplicate/unknown tool ids', () => {
  assert.equal(parseNoteToolPlans('bad').plans.length, 4);
  const fixed = parseNoteToolPlans(JSON.stringify({ version: 1, defaultId: 'bad', plans: [{ id: 'custom', name: 'custom', enabled: ['bold','bold','foo'], order: ['bold','foo','bold'] }] }));
  assert.equal(fixed.defaultId, 'custom');
  assert.deepEqual(fixed.plans[0].enabled, ['bold']);
  assert.equal(fixed.plans[0].order[0], 'bold');
  assert.equal(new Set(fixed.plans[0].order).size, fixed.plans[0].order.length);
});
test('reorder both directions and preserve original source', () => {
  const source = ['h1','bold','italic'] as const;
  assert.deepEqual(moveNoteTool([...source], 'bold', 2), ['h1','italic','bold']);
  assert.deepEqual(moveNoteTool([...source], 'italic', 0), ['italic','h1','bold']);
  assert.deepEqual([...source], ['h1','bold','italic']);
});
test('deleting default transfers default and final plan is protected', () => {
  let value = createNoteToolPlans();
  value = removeNoteToolPlan(value, value.defaultId);
  assert.equal(value.defaultId, value.plans[0].id);
  while (value.plans.length > 1) value = removeNoteToolPlan(value, value.defaultId);
  const original = value;
  assert.equal(removeNoteToolPlan(value, value.defaultId), original);
});

test('R07 reorder affects only enabled slots; original customized v1 order preserved', async () => {
  const {moveEnabledNoteTool}= await import('./noteToolPlans.ts');
  assert.deepEqual(moveEnabledNoteTool(['h2','underline','bold','italic'],['h2','bold','italic'],'italic',0),['italic','underline','h2','bold']);
  const initial=createNoteToolPlans();
  assert.deepEqual(initial.plans[0].enabled,['h2','h3','bold','italic','bullets','task','quote','link','code','ink','image','undo','redo']);
  initial.plans[0].name='我的方案';
  initial.plans[0].enabled=['bold','italic'];
  const restored=parseNoteToolPlans(JSON.stringify(initial));
  assert.equal(restored.plans[0].name,'我的方案');
  assert.deepEqual(restored.plans[0].enabled,['bold','italic']);
});

test('untouched legacy recommendation is upgraded, modified legacy order is not overwritten',()=>{
  const enabled=['h2','bold','italic','bullets','task','quote','link','image','ink','undo','redo','h1','h3','code','divider','numbered','inline-code','underline','strike','table'];
  const v1={id:'recommended',name:'推荐',enabled,order:[...enabled]};
  const old={version:1,defaultId:'recommended',currentId:'recommended',plans:[v1]};
  const upgraded=parseNoteToolPlans(JSON.stringify(old));
  assert.equal(upgraded.plans[0].name,'推荐方案');
  assert.deepEqual(upgraded.plans[0].enabled,createNoteToolPlans().plans[0].enabled);
  const custom={...v1,order:[...v1.order].reverse()};
  const unchanged=parseNoteToolPlans(JSON.stringify({...old,plans:[custom]}));
  assert.equal(unchanged.plans[0].name,'推荐');
  assert.deepEqual(unchanged.plans[0].order.slice(0,20),custom.order);
});
