import {test} from 'node:test';
import assert from 'node:assert/strict';
import {assetToBlob, blobToAsset, isValidAssets, isValidInkBlocks, validImageSourceId} from './noteMedia';
import {createHash} from 'node:crypto';
const base64='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRscAAAAASUVORK5CYII=';
const id='TPBeaVtvhnvwFeEBrM7fy5s03q1pARS0SM2TeWpRu4o=';
const asset={mime:'image/png' as const,base64};
test('native content-addressed image roundtrips exactly',async()=>{
 const blob=assetToBlob(asset);
 assert.deepEqual(await blobToAsset(blob),asset);
 assert.equal(createHash('sha256').update(Buffer.from(await blob.arrayBuffer())).digest('base64').replaceAll('+','-').replaceAll('/','_'),id);
 assert.equal(validImageSourceId(id),true);
 assert.equal(isValidAssets({[id]:asset}),true);
});
test('invalid media format payload and ids fail',async()=>{
 for(const value of [{[id]:{...asset,mime:'image/svg+xml'}},{[id]:{...asset,mime:'image/jpeg'}},{[id]:{...asset,base64:'AAAA'}},{[id]:{...asset,base64:base64+'='}},{invalid:asset}]){
  assert.equal(isValidAssets(value),false);
 }
 await assert.rejects(()=>blobToAsset(new Blob(['<svg/>'],{type:'image/svg+xml'})));
});
test('inline tall ink validated separately from legacy bounds',()=>{
 const stroke={tool:'pen',width:3,points:[[1,2],[800,4096]]};
 assert.equal(isValidInkBlocks({ink:[stroke]}),true);
 assert.equal(isValidInkBlocks({ink:[{...stroke,points:[[1,2],[800,4097]]}]}),false);
 assert.equal(isValidInkBlocks({ink:[{...stroke,width:0}]}),false);
 assert.equal(isValidInkBlocks({ink:[{...stroke,extra:1}]}),false);
 assert.equal(isValidInkBlocks({ink:[{...stroke,points:[[0,0],[Infinity,10]]}]}),false);
});
