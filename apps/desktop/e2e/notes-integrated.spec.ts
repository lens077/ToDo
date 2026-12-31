import {expect,test} from '@playwright/test';
import type {Page} from '@playwright/test';
const source='# Virgo 编辑引擎对照\n\n> 复制给 DSH / Codex，保留原文。\n\n- [ ] 未完成\n- [x] 完成\n\n| 名称 | 状态 |\n| --- | --- |\n| 商品 | 正常 |\n\n```go\nfunc main() { println("你好") }\n```\n\n'+Array.from({length:300},(_,i)=>'第'+String(i+1).padStart(3,'0')+'段：保留中文、English、标点与换行。今天先记录想法，再用 AI 验证工程证据。\n\n').join('');
async function inkState(page:Page){return page.locator('edgeless-editor').evaluate((el:any)=>{
 const surface=el.doc.getBlocksByFlavour('affine:surface')[0].model;
 return surface.elementModels.map((brush:any)=>({type:brush.type,points:brush.points,lineWidth:brush.lineWidth}));
});}
for(const v of [{width:320,height:760},{width:390,height:844},{width:768,height:1024},{width:1280,height:761},{width:1440,height:900}]){
 for(const scheme of ['light','dark'] as const){
 test(`原生 BlockSuite 随记 ${v.width} ${scheme}`,async({page},info)=>{
  await page.setViewportSize(v);await page.emulateMedia({colorScheme:scheme});
  await page.route('**/*',r=>r.request().url().startsWith('http://127.0.0.1:')?r.continue():r.abort());
  await page.addInitScript(()=>Object.defineProperty(navigator,'clipboard',{value:{writeText:async(text:string)=>{(window as any).syntheticClipboard=text;}},configurable:true}));
  await page.goto('/');
  const nav=page.getByRole('navigation',{name:v.width>=720?'主要视图':'底部导航'});
  await nav.getByRole('button',{name:'随记',exact:true}).click();await page.getByRole('button',{name:'新建随记'}).click();
  await page.locator('#inline-capture-text').fill(source);await page.getByRole('button',{name:'存入随记',exact:true}).click();
  await expect(page.locator('page-editor [contenteditable=true]').first()).toBeVisible();
  await expect(page.locator('.affine-page-viewport')).toHaveAttribute('data-theme',scheme);
  if(v.width<720){
   await expect(page.locator('.command-bar')).toBeHidden();
   const more=await page.getByRole('button',{name:'更多格式'}).boundingBox();
   expect(more!.width).toBeGreaterThanOrEqual(44);expect(more!.x+more!.width).toBeLessThanOrEqual(v.width);
  }
  if(await page.getByRole('button',{name:'更多随记操作',exact:true}).isVisible())await page.getByRole('button',{name:'更多随记操作',exact:true}).click();await page.getByRole('button',{name:'全文复制',exact:true}).click();await expect.poll(()=>page.evaluate(()=>(window as any).syntheticClipboard)).toBe(source);
  await page.screenshot({path:info.outputPath('01-edit.png')});
  await page.getByRole('button',{name:'阅读',exact:true}).click();await expect(page.locator('page-editor [contenteditable=true]')).toHaveCount(0);
  await expect(page.locator('page-editor')).toContainText('第300段');
  await page.screenshot({path:info.outputPath('02-read.png')});
  await page.getByRole('button',{name:'手写',exact:true}).click();const ink=page.getByLabel('随记手写页');await expect(ink).toBeVisible();
  await expect.poll(()=>inkState(page)).toEqual([]);
  if(v.width<720){
   const bar=page.locator('.bs-ink-tools');
   expect(await bar.evaluate(e=>e.scrollWidth<=e.clientWidth+1)).toBe(true);
   const back=await page.getByRole('button',{name:'返回编辑'}).boundingBox();
   expect(back!.x).toBeGreaterThanOrEqual(0);expect(back!.x+back!.width).toBeLessThanOrEqual(v.width);
   await page.getByRole('button',{name:'手写工具选项'}).click();await expect(bar.getByRole('slider')).toBeVisible();
  }
  await page.screenshot({path:info.outputPath('03-ink.png')});
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  if(v.width===1280&&scheme==='light'){
   const box=(await ink.boundingBox())!;
   const draw=async(x1:number,y1:number,x2:number,y2:number)=>{await page.mouse.move(x1,y1);await page.mouse.down();await page.mouse.move(x2,y2,{steps:20});await page.mouse.up();};
   await draw(box.x+box.width*.2,box.y+box.height*.3,box.x+box.width*.8,box.y+box.height*.3);
   await expect.poll(async()=>(await inkState(page)).length).toBe(1);
   await page.getByRole('button',{name:'橡皮',exact:true}).click();
   await draw(box.x+box.width*.5,box.y+box.height*.2,box.x+box.width*.5,box.y+box.height*.4);
   await expect.poll(async()=>(await inkState(page)).length).toBe(2);
   await page.getByRole('button',{name:'撤销',exact:true}).click();await expect.poll(async()=>(await inkState(page)).length).toBe(1);
   await page.getByRole('button',{name:'重做',exact:true}).click();await expect.poll(async()=>(await inkState(page)).length).toBe(2);
   if(await page.getByRole('button',{name:'更多随记操作',exact:true}).isVisible())await page.getByRole('button',{name:'更多随记操作',exact:true}).click();await page.getByRole('button',{name:'退出专注',exact:true}).click();await nav.getByRole('button',{name:'收件箱',exact:true}).click();await nav.getByRole('button',{name:'随记',exact:true}).click();await page.getByRole('button',{name:/Virgo 编辑引擎对照/}).first().click();await page.locator('page-editor').waitFor();await page.getByRole('button',{name:'手写',exact:true}).click();await expect.poll(async()=>(await inkState(page)).length).toBe(2);
  }
 });
 }
}
test('new handwriting opens directly and reopens same source',async({page})=>{
 await page.setViewportSize({width:768,height:1024});await page.route('**/*',r=>r.request().url().startsWith('http://127.0.0.1:')?r.continue():r.abort());await page.goto('/');
 await page.getByRole('navigation',{name:'主要视图'}).getByRole('button',{name:'随记',exact:true}).click();await page.getByRole('button',{name:'新建手写',exact:true}).click();
 await expect(page.getByRole('button',{name:'手写',exact:true})).toHaveAttribute('aria-pressed','true');await expect(page.getByLabel('随记手写页')).toBeVisible();await page.getByRole('button',{name:/随记列表/}).click();await page.getByRole('button',{name:/手写随记/}).click();
 await page.getByRole('button',{name:'编辑',exact:true}).click();await expect(page.locator('page-editor')).toContainText('手写随记');
});

test('短高横屏随记保留正文区域', async({page})=>{
  await page.setViewportSize({width:800,height:360});
  await page.goto('/');
  await page.getByRole('navigation',{name:'主要视图'}).getByRole('button',{name:'随记',exact:true}).click();
  await page.getByRole('button',{name:'新建随记'}).click();
  await page.locator('#inline-capture-text').fill('Landscape notes');
  await page.getByRole('button',{name:'存入随记',exact:true}).click();
  await expect(page.locator('page-editor [contenteditable=true]').first()).toBeVisible();
  await expect(page.locator('.command-bar')).toBeHidden();
  const bounds=await page.locator('.bs-stage').boundingBox();
  expect(bounds!.height).toBeGreaterThan(90);
  expect(bounds!.y+bounds!.height).toBeLessThanOrEqual(360);
});
