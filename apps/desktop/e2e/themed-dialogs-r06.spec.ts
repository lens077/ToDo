import {test,expect} from '@playwright/test';
for(const [width,scheme] of [[390,'dark'],[768,'light'],[1440,'dark']] as const) test('主题删除确认与键盘行为 '+width,async({page},info)=>{
 await page.setViewportSize({width,height:900});
 await page.emulateMedia({colorScheme:scheme});
 let natives=0;page.on('dialog',async d=>{natives++;await d.dismiss()});
 await page.goto('/');
 await page.getByRole('button',{name:'随记',exact:true}).click();
 await page.getByRole('button',{name:'新建随记'}).click();
 await page.locator('#inline-capture-text').fill('Dialog-1013-QA');
 await page.getByRole('button',{name:'存入随记',exact:true}).click();
 const del=page.getByRole('button',{name:'删除',exact:true});
 await del.click();
 const dialog=page.getByRole('dialog',{name:'删除这条随记？'});
 await expect(dialog).toContainText('Dialog-1013-QA');
 await expect(dialog.getByRole('button',{name:'取消'})).toBeFocused();
 const [cancel,confirm]=await Promise.all([dialog.getByRole('button',{name:'取消'}).boundingBox(),dialog.getByRole('button',{name:'删除'}).boundingBox()]);
 expect(cancel!.x).toBeLessThan(confirm!.x);
 expect(await dialog.evaluate(e=>e.getBoundingClientRect().width)).toBeLessThanOrEqual(width);
 await page.screenshot({path:info.outputPath('dialog-'+width+'-'+scheme+'.png')});
 await page.keyboard.press('Escape');await expect(dialog).toHaveCount(0);await expect(page.getByRole('heading',{name:'Dialog-1013-QA'})).toBeVisible();
 await del.click();await dialog.getByRole('button',{name:'取消'}).click();await expect(dialog).toHaveCount(0);
 await del.click();await dialog.getByRole('button',{name:'删除'}).click();await expect(page.locator('.capture-summary').filter({hasText:'Dialog-1013-QA'})).toHaveCount(0);
 expect(natives).toBe(0);
});
test('浏览器导入使用主题输入表单，取消不写、确认生成一条',async({page})=>{
 await page.setViewportSize({width:1440,height:900});
 await page.goto('/');
 await page.getByRole('button',{name:'浏览器保存'}).click();
 const dialog=page.getByRole('dialog',{name:'导入网页'});
 await expect(dialog.getByLabel('网页地址')).toBeFocused();
 await dialog.getByLabel('网页地址').fill('https://example.test/dialog');
 await dialog.getByLabel('页面 HTML').fill('<html><head><title>Dialog fixture</title></head><body><article><p>Dialog fixture text.</p></article></body></html>');
 await dialog.getByRole('button',{name:'取消'}).click();
 await expect(page.getByTestId('reading-card').filter({hasText:'示例文章 · example.test'})).toHaveCount(0);
 await page.getByRole('button',{name:'浏览器保存'}).click();
 await dialog.getByLabel('网页地址').fill('https://example.test/dialog');
 await dialog.getByLabel('页面 HTML').fill('<html><head><title>Dialog fixture</title></head><body><article><p>Dialog fixture text.</p></article></body></html>');
 await dialog.getByRole('button',{name:'导入'}).click();
 await expect(dialog).toHaveCount(0);
 await expect(page.getByTestId('reading-card').filter({hasText:'示例文章 · example.test'})).toHaveCount(1);
});
test('Android 导出业务选择用主题对话框，取消不写入，保留显式代理路线',async({browser})=>{
 const ctx=await browser.newContext({viewport:{width:768,height:1024},userAgent:'Mozilla/5.0 (Linux; Android 17) AppleWebKit/537.36 Chrome/140.0.0.0 Mobile Safari/537.36'});
 try{const page=await ctx.newPage();
 await page.addInitScript(()=>{
  let seq=0;const calls:unknown[]=[];Object.assign(window,{exportCalls:calls,__TAURI_INTERNALS__:{metadata:{currentWindow:{label:'main'},currentWebview:{windowLabel:'main',label:'main'}},transformCallback:()=>++seq,unregisterCallback:()=>{},
  async invoke(command:string,args:any={}){
   switch(command){
   case 'reading_network_online':return true;
   case 'desktop_status':return {startup_ms:1,shortcut_status:{status:'registered'}};
   case 'reading_list':return [{id:'fixture',title:'Export fixture',url:'https://example.test/export',site_name:'example.test',kind:'article',parse_status:'ok',added_at:Date.now(),progress_percent:0,word_count:10,reading_minutes:1}];
   case 'reading_change_shelves':case 'capture_list':return [];
   case 'plugin:event|listen':return ++seq;
   case 'reading_export_article_mobile':calls.push(args);if(args.destination==='tree')throw '已取消保存';return {path:'Download/Virgo/fixture.html',dir:'Download/Virgo',images:0,uri:'content://mock/1',receipt_id:'fixture-receipt'};
   default:return null;
   }
  }},__TAURI_EVENT_PLUGIN_INTERNALS__:{unregisterListener(){}}});
 });
 await page.goto('/');
 const card=page.getByTestId('reading-card').filter({hasText:'Export fixture'});
 const launch=async()=>{await card.click({button:'right'});await page.getByRole('menuitem',{name:'代理另存为 HTML',exact:true}).click()};
 const dialog=page.getByRole('dialog',{name:'保存到',exact:true});
 await launch();await expect(dialog).toBeVisible();await dialog.getByRole('button',{name:'取消'}).click();expect(await page.evaluate(()=>(window as any).exportCalls)).toHaveLength(0);
 await launch();await dialog.getByRole('button',{name:/选择其他目录/}).click();
 await expect.poll(()=>page.evaluate(()=>(window as any).exportCalls)).toEqual([expect.objectContaining({destination:'tree',route:'proxy'})]);
 await launch();await dialog.getByRole('button',{name:/下载目录/}).click();
 await expect.poll(()=>page.evaluate(()=>(window as any).exportCalls)).toEqual([expect.objectContaining({destination:'tree',route:'proxy'}),expect.objectContaining({destination:'downloads',route:'proxy'})]);
 }finally{await ctx.close()}
});
