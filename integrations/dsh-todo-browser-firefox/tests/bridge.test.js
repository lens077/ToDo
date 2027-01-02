const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const origin = 'http://localhost:1420';
const request = {channel:'todo-dsh-firefox-v1',type:'open-session',requestId:'fixture',url:'http://localhost:3080/?session=fixture',expiresAt:2500};
const load = (file, context) => vm.runInNewContext(fs.readFileSync(path.join(__dirname,'..',file),'utf8'), context);

function bridge({tabExists=true, failQuery=false, failFocus=false} = {}) {
  let now=1000, onPage, onRuntime, releaseQuery;
  const navigation=[], messages=[];
  const window={
    location:{origin},
    addEventListener(type, fn){ if(type==='message') onPage=fn; },
    postMessage(message, target){ assert.equal(target,origin); messages.push(message); },
  };
  const Date = {now:()=>now};
  const browser={
    runtime:{
      onMessage:{addListener(fn){onRuntime=fn;}},
      sendMessage(m){return onRuntime(m,{tab:{id:9},frameId:0,url:origin});},
    },
    tabs:{
      query(){return new Promise((resolve,reject)=>{releaseQuery=()=>failQuery?reject(new Error('offline')):resolve(tabExists?[{id:3,windowId:7,url:'http://localhost:3080/'}]:[]);});},
      async update(){navigation.push('reused');return {windowId:7};},
      async create(){navigation.push('created');return {windowId:7};},
    },
    windows:{async update(){if(failFocus) throw new Error('focus failed');}},
  };
  load('background.js',{browser,URL,TextEncoder,Date});
  load('content.js',{browser,window,Date});
  return {navigation,messages,async open({nowBeforeSend=1000,nowAfterQuery=1100}={}){
    now=nowBeforeSend;
    onPage({source:window,origin,data:request});
    await new Promise(setImmediate);
    now=nowAfterQuery; if(releaseQuery) releaseQuery();
    await new Promise(setImmediate);
  }};
}
for(const [tabExists,action] of [[true,'reused'],[false,'created']]){
  test('successful '+action+' reaches the waiting page',async()=>{
    const b=bridge({tabExists});await b.open();assert.deepEqual(b.navigation,[action]);
    assert.equal(b.messages.length,1);assert.equal(b.messages[0].requestId,request.requestId);
    assert.equal(b.messages[0].type,'open-session-result');assert.equal(b.messages[0].ok,true);
  });
  test('expired in-flight query never starts '+action,async()=>{
    const b=bridge({tabExists});await b.open({nowAfterQuery:2600});assert.deepEqual(b.navigation,[]);
    assert.equal(b.messages[0]?.ok,false);
  });
}
test('delayed delivery does not extend original deadline',async()=>{
  const b=bridge();await b.open({nowBeforeSend:2400,nowAfterQuery:2600});assert.deepEqual(b.navigation,[]);assert.equal(b.messages[0]?.ok,false);
});
test('a rejected runtime operation still replies so the page can fall back',async()=>{
  const b=bridge({failQuery:true});await b.open();assert.deepEqual(b.navigation,[]);assert.equal(b.messages[0]?.ok,false);
});

test('losing window focus does not turn navigation success into a fallback', async () => {
  const b=bridge({failFocus:true});await b.open();
  assert.deepEqual(b.navigation,['reused']);assert.equal(b.messages[0]?.ok,true);
});
