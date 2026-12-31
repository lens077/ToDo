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
