import {test,expect,type Page} from '@playwright/test';
async function boot(page:Page, clipboard:string, proxyUrl='http://127.0.0.1:7890', holdEmptyLists=false) {
 await page.addInitScript(({clipboard,proxyUrl,holdEmptyLists})=>{
  const calls: {url:string;route:string}[]=[];const records = new Map(); let seq=0;
  const staleLists: (()=>void)[]=[];
  let releaseSync:((report:unknown)=>void)|null=null;
  let syncCalls=0,cancelCalls=0;
  Object.assign(window,{quickCalls:calls,nativeOnline:false,networkCommands:[],
   heldLists:()=>staleLists.length,
   releaseLists:()=>staleLists.splice(0).forEach(release=>release()),
   syncCounts:()=>({syncCalls,cancelCalls}),
   completeSync:(report:unknown)=>releaseSync?.(report),
   __TAURI_INTERNALS__:{
    metadata:{currentWindow:{label:'main'},currentWebview:{windowLabel:'main',label:'main'}},transformCallback:()=>++seq,unregisterCallback:()=>{},
    async invoke(command:string,args:any={}) {
      switch(command){
      case 'desktop_status':return {startup_ms:1,shortcut_status:{status:'registered'}};
      case 'reading_clipboard_text':return clipboard;
      case 'reading_network_settings':return {timeout_secs:10,proxy_on_timeout:false,proxy_url:proxyUrl};
      case 'reading_list':{
        const snapshot=[...records.values()];
        if(holdEmptyLists && snapshot.length===0) await new Promise<void>(res=>staleLists.push(res));
        return snapshot;
      }
      case 'auth_sync_credentials':return {base:'https://sync.example.test',token:'synthetic'};
      case 'reading_sync_now':syncCalls++;return new Promise(res=>{releaseSync=res});
      case 'reading_sync_cancel':cancelCalls++;releaseSync?.({pulled:0,pushed:0,skipped:false,cancelled:true,errors:[]});return true;
      case 'reading_quick_add': {
        calls.push({url:args.url,route:args.route});
        let item=records.get(args.url);
        if(!item){item={id:args.url,url:args.url,title:args.url,site_name:'test',excerpt:'',cover_path:null,word_count:0,reading_minutes:0,added_at:Date.now(),last_opened_at:null,progress_percent:0,read_at:null,annotation_count:0,parse_status:'pending',parse_error:'',kind:'article'};records.set(args.url,item);}
        return item;
      }
      case 'reading_change_shelves':case 'capture_list':return [];
      case 'reading_network_online': return (window as any).nativeOnline;
      case 'reading_set_parse_enabled': (window as any).networkCommands.push(args.enabled);return null;
      case 'reading_resume_pending':(window as any).networkCommands.push('resume');return 0;
      case 'plugin:event|listen':return ++seq;
      default:return null;
      }
    },
  }});
 },{clipboard,proxyUrl,holdEmptyLists});
 await page.goto('/');
 await expect(page.getByRole('button',{name:'代理保存',exact:true})).toBeVisible();
}
const requests=(p:Page)=>p.evaluate(()=>(window as any).quickCalls);
for(const width of [320,390,1440]) test('quick proxy controls '+width,async({page},info)=>{
 await page.setViewportSize({width,height:900});
 await boot(page,'https://example.test/a https://example.test/b');
 const input=page.getByRole('textbox',{name:'文章链接'});
 const proxy=page.getByRole('button',{name:'代理保存',exact:true});
 const save=page.getByRole('button',{name:'保存链接',exact:true});
 await expect(proxy).toBeDisabled();
 await input.fill('https://example.test/manual');
 await expect(proxy).toBeEnabled();
 const p=await proxy.boundingBox(),s=await save.boundingBox();
 expect(p!.x+p!.width).toBeLessThanOrEqual(s!.x+1);
 await expect(page.getByRole('button',{name:'代理导入'})).toBeVisible();
 await page.screenshot({path:info.outputPath('proxy-'+width+'.png')});
 expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
 await proxy.click();await expect(input).toHaveValue('');
 await input.fill('https://example.test/normal');await save.click();
 await expect(input).toHaveValue('');
 await page.getByRole('button',{name:'代理导入'}).click();
 await expect.poll(()=>requests(page)).toEqual([
 {url:'https://example.test/manual',route:'proxy'}, {url:'https://example.test/normal',route:'auto'},
 {url:'https://example.test/a',route:'proxy'}, {url:'https://example.test/b',route:'proxy'}]);
});
test('empty proxy retains draft and clipboard, never switches to direct',async({page})=>{
 await boot(page,'https://example.test/a','');
 const input=page.getByRole('textbox',{name:'文章链接'});await input.fill('https://example.test/manual');
 await page.getByRole('button',{name:'代理保存'}).click();
 await expect(page.getByRole('alert').filter({hasText:'尚未配置代理地址'})).toBeVisible();
 await expect(input).toHaveValue('https://example.test/manual');
 await page.getByRole('button',{name:'代理导入'}).click();
 await expect(page.getByRole('button',{name:'代理导入'})).toBeVisible();
 expect(await requests(page)).toEqual([]);
});

for(const [width,route] of [[320,'fallback'],[390,'proxy'],[1440,'direct']] as const) test('batch strategy '+route+' '+width,async({page},info)=>{
 await page.setViewportSize({width,height:900});await boot(page,'');
 await page.getByRole('button',{name:'批量导入',exact:true}).click();
 const panel=page.locator('.reading-batch');
 const strategy=panel.getByRole('combobox',{name:'批量导入策略'});
 await expect(strategy).toHaveValue('fallback');
 expect(await strategy.locator('option').count()).toBe(3);
 await strategy.selectOption(route);
 await panel.getByLabel('批量导入内容').fill('https://example.test/a\nhttps://example.test/b\nhttps://example.test/a');
 expect(await panel.evaluate(el=>el.scrollWidth-el.clientWidth)).toBeLessThanOrEqual(1);
 await panel.screenshot({path:info.outputPath('batch-'+width+'.png')});
 await panel.getByRole('button',{name:'导入',exact:true}).click();
 await expect(panel).toHaveCount(0);
 await expect.poll(()=>requests(page)).toEqual([{url:'https://example.test/a',route},{url:'https://example.test/b',route}]);
});
test('batch missing proxy preserves input; direct remains available',async({page})=>{
 await boot(page,'','');
 await page.getByRole('button',{name:'批量导入',exact:true}).click();
 const panel=page.locator('.reading-batch');
 const input=panel.getByLabel('批量导入内容');
 await input.fill('https://example.test/a\nhttps://example.test/b');
 for(const route of ['fallback','proxy']){
   await panel.getByRole('combobox').selectOption(route);
   await panel.getByRole('button',{name:'导入',exact:true}).click();
   await expect(panel.getByRole('alert')).toContainText('尚未配置代理地址');
   await expect(input).toHaveValue('https://example.test/a\nhttps://example.test/b');
   expect(await requests(page)).toEqual([]);
 }
 await panel.getByRole('combobox').selectOption('direct');
 await panel.getByRole('button',{name:'导入',exact:true}).click();
 await expect.poll(()=>requests(page)).toEqual([{url:'https://example.test/a',route:'direct'},{url:'https://example.test/b',route:'direct'}]);
});

test('Android native network signal overrides WebView online and resumes queued article',async({browser})=>{
 const ctx=await browser.newContext({userAgent:'Mozilla/5.0 (Linux; Android 17) AppleWebKit/537.36 Chrome/140.0.0.0 Mobile Safari/537.36',viewport:{width:390,height:844}});
 try{
 const page=await ctx.newPage(); await boot(page,'');
 await expect(page.locator('.r6-net')).toHaveCount(0);
 expect(await page.evaluate(()=>navigator.onLine)).toBe(true);
 const input=page.getByRole('textbox',{name:'文章链接'});
 await input.fill('https://example.test/offline'); await page.getByRole('button',{name:'代理保存'}).click();
 await expect(page.getByTestId('reading-card').filter({hasText:'https://example.test/offline'})).toHaveAttribute('data-parse-status','pending');
 await expect.poll(()=>page.evaluate(()=>(window as any).networkCommands)).toEqual([false]);
 await page.evaluate(()=>{(window as any).nativeOnline=true});
 await expect(page.locator('.r6-net')).toHaveCount(0);
 await expect.poll(()=>page.evaluate(()=>(window as any).networkCommands)).toEqual([false,true,'resume']);
 expect(await requests(page)).toEqual([{url:'https://example.test/offline',route:'proxy'}]);
 }finally{await ctx.close();}
});


test('an older list IPC cannot hide a newly saved local entry',async({page})=>{
 await boot(page,'','http://127.0.0.1:7890',true);
 await expect.poll(()=>page.evaluate(()=>(window as any).heldLists())).toBeGreaterThan(0);
 await page.getByRole('textbox',{name:'文章链接'}).fill('https://example.test/local-new');
 await page.getByRole('button',{name:'保存链接',exact:true}).click();
 const newest=page.getByTestId('reading-card').filter({hasText:'https://example.test/local-new'});
 await expect(newest).toBeVisible();
 await page.evaluate(()=>(window as any).releaseLists());
 await expect.poll(()=>page.evaluate(()=>(window as any).heldLists())).toBe(0);
 await expect(newest).toBeVisible();
 await expect(page.getByTestId('reading-card').first()).toContainText('https://example.test/local-new');
});

for(const width of [320,1440]) test('sync direct action and honest states '+width,async({page},info)=>{
 await page.setViewportSize({width,height:900}); await boot(page,'');
 const control=page.locator('.reading-sync');
 const button=control.locator('button.inbox-sync');
 await expect(button).toHaveText('同步');
 await expect(page.getByText('已联网',{exact:true})).toHaveCount(0);
 await expect(page.getByText('立即对账',{exact:true})).toHaveCount(0);
 await button.click();
 await expect(button).toHaveText('同步中…');
 await expect(button).toBeDisabled();
 await expect.poll(()=>page.evaluate(()=>(window as any).syncCounts())).toEqual({syncCalls:1,cancelCalls:0});
 await control.screenshot({path:info.outputPath('sync-busy-'+width+'.png')});
 await page.evaluate(()=>(window as any).completeSync({pulled:0,pushed:1,skipped:false,cancelled:false,errors:[]}));
 await expect(button).toHaveText('已同步');
 await button.click();
 await page.evaluate(()=>(window as any).completeSync({pulled:0,pushed:0,skipped:false,cancelled:false,errors:['synthetic failure']}));
 await expect(button).toHaveText('重试同步');
 await button.click();
 await control.getByRole('button',{name:'取消同步'}).click();
 await expect(button).toHaveText('同步');
 await expect.poll(()=>page.evaluate(()=>(window as any).syncCounts())).toEqual({syncCalls:3,cancelCalls:1});
 await expect(page.locator('.reading-sync__panel')).toHaveCount(0);
 expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
});

test('server backoff blocks repeated manual requests, then enables retry',async({page})=>{
 await boot(page,'');
 const button=page.locator('button.inbox-sync');
 await button.click();
 await expect.poll(()=>page.evaluate(()=>(window as any).syncCounts())).toEqual({syncCalls:1,cancelCalls:0});
 await page.evaluate(()=>(window as any).completeSync({pulled:0,pushed:0,skipped:false,cancelled:false,errors:['limited'],retry_after_secs:1}));
 await expect(button).toHaveText('稍后重试');
 await expect(button).toBeDisabled();
 await expect(button).toHaveText('重试同步',{timeout:3000});
 await expect(button).toBeEnabled();
 expect(await page.evaluate(()=>(window as any).syncCounts())).toEqual({syncCalls:1,cancelCalls:0});
});
