import {expect,test,type Page} from '@playwright/test';
async function open(page:Page,width:number){
 await page.setViewportSize({width,height:820});
 await page.addInitScript(()=>Object.defineProperty(navigator,'clipboard',{value:{writeText:async(text:string)=>{(window as any).syntheticClipboard=text;}},configurable:true}));
 await page.goto('/');
 const nav=page.getByRole('navigation',{name:width>=720?'主要视图':'底部导航'});
 await nav.getByRole('button',{name:'随记',exact:true}).click();await page.getByRole('button',{name:'新建随记'}).click();
 await page.locator('#inline-capture-text').fill('First paragraph\n\nSecond paragraph');await page.getByRole('button',{name:'存入随记',exact:true}).click();
 await expect(page.locator('page-editor [contenteditable=true]').first()).toBeVisible();
}
async function action(page:Page,label:string){
 const button=page.getByRole('toolbar',{name:'文字格式'}).getByRole('button',{name:label,exact:true}).filter({visible:true});
 if(await button.count()===0){await page.getByRole('button',{name:'更多格式',exact:true}).click();}
 if(await button.count())await button.first().click();else await page.getByRole('group',{name:'更多格式'}).getByRole('button',{name:label,exact:true}).click();
}
async function model(page:Page){return page.locator('page-editor').evaluate((el:any)=>el.doc.getBlocksByFlavour('affine:note')[0].model.children.map((m:any)=>({id:m.id,flavour:m.flavour,type:m.type,text:m.text?.toString(),sourceId:m.sourceId})))}
for(const width of [1280,768,390])test('真实格式与正文块 '+width,async({page})=>{
 await open(page,width);
 const paragraph=page.locator('affine-paragraph').filter({hasText:'First paragraph'}).first();await paragraph.locator('[data-v-text]').click();await paragraph.locator('[data-v-text]').evaluate(el=>{const r=document.createRange();r.selectNodeContents(el);const s=getSelection()!;s.removeAllRanges();s.addRange(r);});await page.waitForTimeout(250);
 await action(page,'二级标题');await expect.poll(async()=>(await model(page))[0].type).toBe('h2');
 if(await page.getByRole('button',{name:'更多随记操作',exact:true}).isVisible())await page.getByRole('button',{name:'更多随记操作',exact:true}).click();await page.getByRole('button',{name:'全文复制',exact:true}).click();await expect.poll(()=>page.evaluate(()=>(window as any).syntheticClipboard)).toContain('## First paragraph');
 await page.screenshot({path:test.info().outputPath('format.png')});
 await page.locator('affine-paragraph').filter({hasText:'Second paragraph'}).first().click();
 await action(page,'插入手写块');
 await expect(page.getByLabel('随记手写页')).toBeVisible({timeout:10000});
 const box=(await page.getByLabel('随记手写页').boundingBox())!;
 await page.mouse.move(box.x+box.width*.3,box.y+box.height*.3);await page.mouse.down();await page.mouse.move(box.x+box.width*.7,box.y+box.height*.5,{steps:15});await page.mouse.up();
 await page.getByRole('button',{name:'返回编辑',exact:true}).click();
 await expect(page.locator('page-editor')).toBeVisible({timeout:10000});
 await expect.poll(async()=>(await model(page)).filter((m:any)=>m.flavour==='affine:image').length).toBe(1);
 await expect.poll(()=>page.locator('page-editor').evaluate((el:any)=>{const p=el.std.selection.find('text');const id=getSelection()?.anchorNode?.parentElement?.closest('[data-block-id]')?.getAttribute('data-block-id');return Boolean(p&&id===p.from.blockId&&el.doc.getBlockById(id)?.text?.length===0&&document.activeElement?.matches('[contenteditable=true]'));})).toBe(true);
 await page.keyboard.type('After ink');
 await expect.poll(async()=>(await model(page)).some((m:any)=>m.text==='After ink')).toBe(true);
 if(await page.getByRole('button',{name:'更多随记操作',exact:true}).isVisible())await page.getByRole('button',{name:'更多随记操作',exact:true}).click();await page.getByRole('button',{name:'全文复制',exact:true}).click();
 await expect.poll(()=>page.evaluate(()=>(window as any).syntheticClipboard)).toContain('After ink');
 const markdown=await page.evaluate(()=>(window as any).syntheticClipboard as string);
 expect(markdown.indexOf('Second paragraph')).toBeLessThan(markdown.indexOf('assets/'));expect(markdown.indexOf('assets/')).toBeLessThan(markdown.indexOf('After ink'));
 await page.screenshot({path:test.info().outputPath('mixed.png')});
 await page.locator('affine-paragraph').filter({hasText:'After ink'}).locator('[data-v-text]').click();
 const png=Buffer.from(await page.evaluate(()=>{const c=document.createElement('canvas');c.width=120;c.height=60;const ctx=c.getContext('2d')!;ctx.fillStyle='#a33';ctx.fillRect(0,0,120,60);return c.toDataURL().split(',')[1];}),'base64');
 const chooser=page.waitForEvent('filechooser');await action(page,'图片');await (await chooser).setFiles({name:'fixture.png',mimeType:'image/png',buffer:png});
 await expect.poll(async()=>(await model(page)).filter((m:any)=>m.flavour==='affine:image').length).toBe(2);
 if(await page.getByRole('button',{name:'更多随记操作',exact:true}).isVisible())await page.getByRole('button',{name:'更多随记操作',exact:true}).click();await page.getByRole('button',{name:'保存',exact:true}).click();
 const nav=page.getByRole('navigation',{name:width>=720?'主要视图':'底部导航'});
 await nav.getByRole('button',{name:'收件箱',exact:true}).click();
 await nav.getByRole('button',{name:'随记',exact:true}).click();
 await page.getByRole('button',{name:/First paragraph/}).first().click();
 await expect.poll(async()=>(await model(page)).some((m:any)=>m.text==='After ink')).toBe(true);
 await expect(page.locator('affine-image img')).toHaveCount(2);
 await page.getByRole('button',{name:'继续手写',exact:true}).click();await expect(page.getByLabel('随记手写页')).toBeVisible();
 await expect.poll(()=>page.locator('edgeless-editor').evaluate((el:any)=>el.doc.getBlocksByFlavour('affine:surface')[0].model.elementModels.length)).toBeGreaterThan(0);
});

test('真实编辑方案、移动和折叠栏容量',async({page})=>{
 await open(page,1280);
 await page.getByRole('button',{name:'折叠索引'}).click();
 await expect(page.locator('[data-note-format-dock] [role=toolbar]')).toBeVisible();
 const more=page.getByRole('button',{name:'更多格式',exact:true});await more.click();await page.getByRole('button',{name:'编辑工具方案',exact:true}).click();
 const dialog=page.getByRole('dialog',{name:'编辑工具方案'});await expect(dialog).toBeVisible();
 expect(await dialog.getByLabel('当前方案').locator('option').count()).toBe(4);
 await dialog.getByRole('button',{name:'复制',exact:true}).click();await dialog.getByLabel('名称').fill('测试方案');
 await dialog.getByRole('button',{name:'设为默认',exact:true}).click();
 const row=dialog.locator('.note-format-order-row').filter({hasText:'粗体'}).first();await row.getByRole('checkbox').uncheck();
 await dialog.getByRole('button',{name:'下移二级标题'}).click();
 await dialog.getByRole('button',{name:'关闭',exact:true}).click();
 await expect(page.getByRole('toolbar',{name:'文字格式'}).getByRole('button',{name:'粗体',exact:true})).toHaveCount(0);
 await page.getByRole('button',{name:'展开索引'}).click();
 for(const width of [320,390,768,1024,1280,1440]){
  await page.setViewportSize({width,height:700});
  const bar=page.getByRole('toolbar',{name:'文字格式'});await expect(bar).toBeVisible();
  await expect.poll(()=>bar.evaluate(el=>{const b=el.getBoundingClientRect();return [...el.querySelectorAll('button')].every(c=>{const r=c.getBoundingClientRect();return r.width>=31&&r.height>=31&&r.left>=b.left-1&&r.right<=b.right+1&&r.top>=b.top-1&&r.bottom<=b.bottom+1});})).toBe(true);
  await expect(page.getByRole('button',{name:'更多格式',exact:true})).toBeVisible();
 }
 const stored=await page.evaluate(()=>JSON.parse(localStorage.getItem('virgo.note-tool-plans.v1')!));expect(stored.plans.find((p:any)=>p.id===stored.defaultId).name).toBe('测试方案');expect(stored.plans.find((p:any)=>p.id===stored.defaultId).enabled).not.toContain('bold');
});

test('长手写正文块内部滚动、返回和擦除',async({page})=>{
 await open(page,1280);await page.locator('affine-paragraph').filter({hasText:'Second paragraph'}).locator('[data-v-text]').click();
 await action(page,'插入手写块');const input=page.getByLabel('随记手写页');await expect(input).toBeVisible();
 const box=(await input.boundingBox())!;const drag=async(x1:number,y1:number,x2:number,y2:number)=>{await page.mouse.move(box.x+box.width*x1,box.y+box.height*y1);await page.mouse.down();await page.mouse.move(box.x+box.width*x2,box.y+box.height*y2,{steps:15});await page.mouse.up();};
 const count=()=>page.locator('edgeless-editor').evaluate((el:any)=>el.doc.getBlocksByFlavour('affine:surface')[0].model.elementModels.length);
 await drag(.3,.4,.7,.4);await expect.poll(count).toBe(1);
 await page.getByRole('button',{name:'平移',exact:true}).click();for(let i=0;i<4;i++)await drag(.5,.8,.5,.2);
 await page.getByRole('button',{name:'笔',exact:true}).click();await drag(.3,.5,.7,.5);await expect.poll(count).toBe(2);
 await page.getByRole('button',{name:'橡皮',exact:true}).click();await drag(.5,.45,.5,.55);await expect.poll(count).toBe(3);
 await page.getByRole('button',{name:'撤销',exact:true}).click();await expect.poll(count).toBe(2);
 await page.getByRole('button',{name:'返回编辑',exact:true}).click();const image=page.locator('affine-image[data-virgo-ink-block] .affine-image-container');
 await expect(image).toBeVisible();await expect.poll(()=>image.evaluate(e=>e.scrollHeight>e.clientHeight&&e.clientHeight<=480)).toBe(true);
 await image.evaluate(e=>e.scrollTop=e.scrollHeight);expect(await image.evaluate(e=>e.scrollTop+e.clientHeight>=e.scrollHeight-2)).toBe(true);
 await expect(page.getByRole('button',{name:'继续手写',exact:true})).toBeVisible();
 await page.screenshot({path:test.info().outputPath('tall-ink-scroll.png')});
});
