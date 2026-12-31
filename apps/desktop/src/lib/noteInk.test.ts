import {test} from 'node:test';
import assert from 'node:assert/strict';
import {decodeInk,encodeInk,eraseSquare,sweepErase} from './noteInk.ts';
import {preserveMarkdownEdit,preserveMarkdownAppend} from './noteMarkdown.ts';
test('legacy strokes are read at unchanged coordinates and width defaults',()=>{
 const raw='[{"tool":"pen","points":[[20,30],[200,30],[380,30],[600,30]]},{"tool":"highlight","points":[[40,60],[200,60],[360,60]]}]';
 const rows=decodeInk(raw);assert.equal(rows[0].width,3.2);assert.equal(rows[1].width,13);assert.deepEqual(rows[0].points,[[20,30],[200,30],[380,30],[600,30]]);assert.deepEqual(decodeInk(encodeInk(rows)),rows);
 assert.throws(()=>decodeInk('{"version":99,"strokes":[]}'));
});
test('square clipping cuts a sparse line only inside rectangle and retains both ends',()=>{
 const original=[{tool:'pen' as const,width:4,points:[[20,30],[200,30],[380,30],[600,30]] as [number,number][]}];
 const r=eraseSquare(original,[300,30],24);
 assert.equal(r.length,2);assert.deepEqual(r[0].points.at(-1),[286,30]);assert.deepEqual(r[1].points[0],[314,30]);assert.deepEqual(r[0].points[0],[20,30]);assert.deepEqual(r[1].points.at(-1),[600,30]);assert.deepEqual(sweepErase(original,[300,5],[300,55],24),r);
});
test('raw Markdown remains exact for unchanged normalization and safe text edits',()=>{
 const raw='- [ ] 未完成\n\n| 名称 | 状态 |\n| --- | --- |\n| 商品 | 正常 |\n\n原文\n\n';
 const canon='* [ ] 未完成\n\n| 名称 | 状态 |\n| -- | -- |\n| 商品 | 正常 |\n\n原文\n';
 assert.equal(preserveMarkdownEdit(raw,canon,canon),raw);
 assert.equal(preserveMarkdownEdit(raw,canon,canon.replace('原文','新增原文')),raw.replace('原文','新增原文'));
 assert.equal(preserveMarkdownEdit(raw,canon,canon.replace('* [ ]','1. [ ]')),null);
});

test('appending native paragraph preserves all original bytes and missing separator',()=>{assert.equal(preserveMarkdownAppend('正文开头','正文开头\n','正文开头\n\n补充\n'),'正文开头\n\n补充\n');assert.equal(preserveMarkdownAppend('正文开头\n\n','正文开头\n','正文开头\n\n补充\n'),'正文开头\n\n补充\n');assert.equal(preserveMarkdownAppend('正文开头','正文开头\n','改变正文\n\n补充\n'),null);});
