// Run against local Vite (:5173) and a pnpm build preview (:5191).
// Requires Playwright on NODE_PATH. Local API data are mocked; static data must come from real exports.
// (cd server && uv run python ../scripts/static-fixture.py <fixture-courses>)
// MARGINALIA_COURSES=<fixture-courses> pnpm build
// WEB_STATIC_ONLY=1 WEB_STATIC_URL=http://127.0.0.1:5178/<base> node scripts/web-regression.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const local = process.env.WEB_LOCAL_URL || 'http://127.0.0.1:5173';
const preview = process.env.WEB_STATIC_URL || 'http://127.0.0.1:5191';
const image = `<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="900"><rect width="1600" height="900" fill="#eaf0eb"/><text x="100" y="180" font-size="64" fill="#24514b">Generated fixture</text><rect x="100" y="300" width="400" height="200" fill="#bdd5ce"/><rect x="650" y="300" width="400" height="200" fill="#d7cda9"/><text x="100" y="750" font-size="32">No course content</text></svg>`;
const meta = { status:'generated', updatedAt:'2026-11-03T00:00:00Z' };
const info = { id:'fixture',uid:'uid-fixture',title:'介面驗證課程',subtitle:'僅使用合成資料',deckCount:1,videoCount:1,updatedAt:meta.updatedAt,videoUrls:{'video-b':'https://example.com/fixture.mp4'} };
const course = { info, decks:[{id:'deck',title:'測試簡報',slideCount:2}], videos:[{id:'video-b',title:'測試影片',duration:100,source:'materials/test.mp4'}],status:{} };
const slides = [1,2].map(index=>({index,title:`測試投影片 ${index}`,image:'/fixture.svg',thumb:'/fixture.svg',ranges:[{video:'video-b',start:12,end:24}],note:meta}));
const markdown = '# 合成筆記\n\n資料契約驗證 [00:12](video:video-b?t=12)。\n\n[拒絕郵件](mailto:test@example.com) [拒絕腳本](javascript:alert(1))\n\n<details><summary>補充</summary>安全的折疊文字</details>\n\n<script>window.injected=true</script><img src=x onerror="window.injected=true">';
const deck = {deck:course.decks[0],slides,notes:{'1':{markdown},'2':{markdown:'第二頁原始筆記',meta}}};
const account={id:'claude',provider:'claude',label:'測試帳號',loggedIn:true,models:[{id:'sonnet',label:'Sonnet'}],efforts:['medium']};
const NOTES = 'section[aria-label="筆記"]';
const json = (route,body)=>route.fulfill({contentType:'application/json',body:JSON.stringify(body)});
const exportInfo={version:'list-1',contents:{decks:1,slides:2,notes:2,editedNotes:1,speakerNotes:1,transcripts:1,unconverted:['還沒轉換的簡報'],exams:[{id:'midterm',title:'期中考',sections:2,editedSections:1,questions:3,withheld:false},{id:'final',title:'期末考',sections:0,editedSections:0,questions:0,withheld:true}],videos:[{id:'video-b',title:'測試影片'}]},latest:null};
// `store` is what the server has for page 1; tabs of one scenario share it.
const noteStore=()=>({note:{markdown,meta,review:null,version:'v1'},count:1,saves:0,delay:1000,export:exportInfo});
async function fixture(page,store=noteStore()) {
 const requests=[];
 await page.route('**/fixture.svg',r=>r.fulfill({contentType:'image/svg+xml',body:image}));
 await page.addInitScript(()=>{
  window.sources=[];
  window.EventSource=class {
   constructor(){this.listeners={};this.closed=false;window.sources.push(this);}
   addEventListener(name,fn){(this.listeners[name]??=[]).push(fn);}
   close(){this.closed=true;}
   emit(name,body){for(const fn of this.listeners[name]??[])fn({data:JSON.stringify(body)});}
  };
 });
 const review={findings:[{reviewer:'correctness',severity:'high',quote:'資料契約驗證',problem:'時間點對不上老師講的內容',fix:'改成 [00:14](video:video-b?t=14)'},{reviewer:'style',severity:'low',quote:'',problem:'可以加一張圖',fix:''}],unresolved:[{reviewer:'correctness',severity:'high',quote:'資料契約驗證',problem:'時間點對不上老師講的內容',fix:'改成 [00:14](video:video-b?t=14)'}],revised:true,reviewedAt:meta.updatedAt};
 const job={id:'job-1',course:'fixture',kind:'pipeline',state:'running',progress:0,message:'等待進度',steps:[]};
 let jobReads=0;const started=[];
 await page.route('**/api/**',async route=>{
  const request=route.request(), path=new URL(request.url()).pathname;
  requests.push({path,method:request.method(),body:request.postData(),headers:request.headers()});
  if(path==='/api/courses')return json(route,[info]);
  if(path==='/api/courses/fixture')return json(route,course);
  if(path.endsWith('/alignment'))return json(route,{videos:{},segments:Array.from({length:100},(_,i)=>({video:'video-b',start:i,end:i+1,deck:'deck',slide:1}))});
  if(path.endsWith('/decks/deck'))return json(route,{deck:deck.deck,slides});
  if(path.includes('/notes/')) {
   if(request.method()==='PUT'){
    await new Promise(resolve=>setTimeout(resolve,store.delay));
    const body=JSON.parse(request.postData());
    if(!('version' in body)||(body.version!==store.note.version&&body.markdown!==store.note.markdown)){
     const {review:_,...current}=store.note;
     return route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'這份內容在別的地方改過了',current})});
    }
    store.saves++;
    store.note={markdown:body.markdown,meta:{...meta,status:'edited'},review:null,version:`v${++store.count}`};
    return json(route,{meta:store.note.meta,version:store.note.version}).catch(()=>{});
   }
   return json(route,path.endsWith('/1')?{...store.note,review}:{markdown:'第二頁原始筆記',meta,review:null,version:'p2'});
  }
  if(path.endsWith('/transcript'))return json(route,{segments:[{start:14,end:18,text:'合成逐字稿'}],partial:false});
  if(path.endsWith('/accounts'))return json(route,[account]);
  if(path.endsWith('/chats'))return json(route,[]);
  if(path.endsWith('/exams'))return json(route,[]);
  if(path==='/api/agents/chat') return route.fulfill({contentType:'text/event-stream',body:'data: {"type":"start","chatId":"fixture-chat"}\r\n\r\ndata: {"type":"text","delta":"合成串流回覆"}\r\n\r\ndata: {"type":"done","chatId":"fixture-chat"}\r\n\r\n'});
  if(path.endsWith('/decks/deck/assets'))return json(route,{path:'assets/pasted-0123456789.png'});
  if(path.endsWith('/upload'))return json(route,{saved:['materials/tiny.pdf'],manifest:{decks:[],videos:[]}});
  if(path.endsWith('/scan'))return json(route,{decks:[],videos:[]});
  if(path.endsWith('/fixture/jobs')){started.push(JSON.parse(request.postData()));return json(route,{id:job.id});}
  if(path==='/api/jobs'){jobReads++;return json(route,started.length?[job]:[]);}
  if(path==='/api/jobs/job-1/cancel'){Object.assign(job,{state:'cancelled',message:'已取消'});return json(route,job);}
  if(path==='/api/trash')return json(route,[]);
  if(path.endsWith('/fixture/export'))return json(route,store.export);
  throw new Error(`Unhandled fixture: ${path}`);
 });
 return {requests,job,started,store,jobReads:()=>jobReads};
}
async function exportedStatic(browser) {
 const page=await browser.newPage({viewport:{width:1440,height:1000}});
 const api=[], errors=[], failures=[];
 page.on('pageerror',e=>errors.push(e.message));
 page.on('response',r=>{if(r.status()>=400)failures.push(r.url());});
 await page.route('**/api/**',route=>{api.push(route.request().url());return route.abort();});
 await page.route('https://example.com/**',route=>route.abort());
 const noEditing=async()=>{
  assert.equal(await page.locator('aside[aria-label="AI 助教"],.cm-content,input[type=file]').count(),0);
  assert.equal(await page.getByRole('tab',{name:'筆記檢查',exact:true}).count(),0);
  for(const name of ['編輯','產生筆記','重新掃描資料夾','AI 助教','問助教'])
   assert.equal(await page.getByRole('button',{name,exact:true}).count(),0);
 };
 try {
  // APIRequestContext bypasses page.route: these probes exercise the actual preview server.
  for(const path of ['/files/fixture/generated/decks/deck/slides/001.webp','/files/fixture/generated/decks/deck/thumbs/001.webp','/files/fixture/notes/deck/assets/架構圖.svg']){
   const response=await page.request.get(preview+path);
   assert.equal(response.status(),200,path);
   assert.match(response.headers()['content-type'],/^image\//);
   assert((await response.body()).length>0);
  }
  const origin=new URL(preview).origin;
  for(const url of new Set([origin+'/api/health',preview+'/api/health',preview+'/files/unexported/materials/secret.mp4'])){
   const response=await page.request.get(url,{headers:{Accept:'application/json'}});
   assert.equal(response.status(),404,url);
  }
  console.log('PASS actual preview HTTP: exported slides/thumbs/SVG return 200; API and unexported files return 404');
  await page.goto(preview+'/');
  await page.getByRole('heading',{name:'我的課程',exact:true}).waitFor();
  await noEditing();
  await page.goto(preview+'/c/fixture');
  await page.getByRole('heading',{name:'靜態驗證課程',exact:true}).waitFor();
  await noEditing();
  assert.equal(await page.locator('a[href*="/d/hidden/"]').count(),0);
  await page.goto(preview+'/c/fixture/d/deck/1');
  await page.locator(NOTES+' .mermaid-block svg').first().waitFor();
  await page.locator(NOTES+' mark').waitFor();
  await page.getByText('重點',{exact:true}).waitFor();
  assert.equal(await page.locator(NOTES+' button.timestamp').count(),3);
  assert(await page.locator(NOTES+' img').evaluateAll(imgs=>imgs.length>0&&imgs.every(i=>i.complete&&i.naturalWidth>0)));
  assert(await page.locator('img').evaluateAll(imgs=>imgs.every(i=>i.complete&&i.naturalWidth>0)));
  await noEditing();
  for(const [label,video] of [['中文影片','chinese'],['編碼影片','chinese'],['00:12','ascii']]){
   await page.getByRole('button',{name:label,exact:true}).first().click();
   assert.equal(await page.locator('video').getAttribute('src'),`https://example.com/public-videos/${video}.mp4`);
   await page.getByRole('button',{name:'關閉播放器'}).click();
  }
  await page.setViewportSize({width:375,height:812});
  await page.getByRole('tab',{name:'筆記',exact:true}).first().click();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),375);
  await noEditing();
  await page.goto(preview+'/c/text-only/d/deck/1');
  await page.locator(NOTES+' .prose-note').waitFor();
  assert.equal(await page.locator('button.timestamp').count(),0);
  assert((await page.locator(NOTES+' .prose-note').innerText()).includes('00:12'));
  // Exam prep in the static reader: handout and quiz read-only, answers checked in the browser, no agent.
  // Preview answers unknown paths with index.html; what matters is that the upload's text is never served.
  for(const url of [preview+'/files/fixture/exams/midterm/uploads/secret-paper.md',preview+'/files/fixture/exams/midterm/attempts/'+'a'.repeat(32)+'.json']){
   const response=await page.request.get(url,{headers:{Accept:'application/json'}});
   assert(response.status()===404||!(await response.text()).includes('不可匯出'),url);
  }
  await page.setViewportSize({width:1440,height:1000});
  await page.goto(preview+'/c/fixture');
  await page.getByRole('link',{name:/期中考/}).click();
  await page.waitForURL('**/exam/midterm/handout');
  await page.locator('.prose-note mark').waitFor();
  await page.waitForFunction(()=>{const i=document.querySelector('.prose-note img[alt="投影片"]');return i?.complete&&i.naturalWidth>0;});
  assert.equal(await page.locator('.prose-note img[alt="隱藏"]').count(),0);
  assert.equal(await page.getByRole('link',{name:'準備',exact:true}).count(),0);
  await noEditing();
  await page.getByRole('link',{name:'模擬考',exact:true}).click();
  await page.getByText('合成選擇題').waitFor();
  assert.equal(await page.getByText('合成詳解').count(),0);
  await page.getByLabel(/對/).check();
  await page.getByRole('textbox',{name:/的答案/}).last().fill('合成作答');
  await page.getByRole('button',{name:'交卷並對答案'}).click();
  await page.getByText('合成詳解').waitFor();
  await page.getByText('合成參考答案').waitFor();
  assert.equal(await page.getByRole('button',{name:/AI 批改/}).count(),0);
  assert(await page.evaluate(()=>JSON.parse(localStorage.getItem('marginalia.exam.fixture.midterm'))[0].score===2));
  await page.goto(preview+'/c/fixture/edit');
  await page.waitForURL(preview+'/');
  await noEditing();
  assert.deepEqual(api,[]);assert.deepEqual(errors,[]);assert.deepEqual(failures,[]);
  console.log('PASS actual static export: course/deck JSON, subpath, images, mermaid/highlight/callout, Unicode video URLs, text timestamps, mobile and read-only routes, exam handout/quiz with local checking');
 } finally {await page.close();}
}
async function unicodeVideoLinks(browser, base) {
 const page=await browser.newPage();
 try {
  await fixture(page);
  const unicodeMarkdown='[中文影片](video:課堂一?t=12) [編碼影片](video:%E8%AA%B2%E5%A0%82%E4%B8%80?t=24) [ASCII影片](video:video-b?t=12) [未知影片](video:不存在?t=12) [拒絕腳本](javascript:alert(1)) [拒絕資料](data:text/html,test)';
  const unicodeCourse={...course,info:{...info,videoUrls:{'課堂一':'https://example.com/public-videos/chinese.mp4','video-b':'https://example.com/public-videos/ascii.mp4'}},videos:[...course.videos,{id:'課堂一',source:'materials/chinese.mp4',title:'中文影片',duration:100}]};
  await page.route('**/api/courses/fixture',route=>json(route,unicodeCourse));
  await page.route('**/api/courses/fixture/decks/deck/notes/1',route=>json(route,{markdown:unicodeMarkdown,meta,review:null}));
  await page.route('**/files/fixture/**',route=>route.abort());
  await page.route('https://example.com/public-videos/**',route=>route.abort());
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.getByRole('button',{name:'中文影片',exact:true}).waitFor();
  assert.equal(await page.locator(NOTES+' button.timestamp').count(),3);
  for(const [label,video] of [['中文影片','chinese'],['編碼影片','chinese'],['ASCII影片','ascii']]){
   await page.getByRole('button',{name:label,exact:true}).click();
   const expected=`/files/fixture/materials/${video==='ascii'?'test':video}.mp4`;
   assert.equal(await page.locator('video').getAttribute('src'),expected);
   await page.getByRole('button',{name:'關閉播放器'}).click();
  }
  assert.equal(await page.locator('a[href^="javascript:"],a[href^="data:"]').count(),0);
  assert.equal(await page.getByRole('button',{name:'未知影片',exact:true}).count(),0);
  console.log('PASS Unicode literal/encoded timestamps and manifest lookup in local mode');
 }finally{await page.close();}
}
async function mermaidStaysLocal(browser, base) {
 const page=await browser.newPage();
 try {
  await fixture(page);
  const remote=[];
  await page.route('https://evil.example/**',route=>{remote.push(route.request().url());route.abort();});
  const diagram=[
   '```mermaid\n%%{init: {"themeCSS": ".node rect { fill: url(https://evil.example/theme) }"}}%%\nflowchart LR\n  A["<img src=\'https://evil.example/label.png\' width=\'20\'> 標籤"] --> B["下一步"]\n```',
   '```mermaid\nflowchart TD\n  C@{ img: "https://evil.example/shape.png", label: "圖", pos: "t", w: 60, h: 60, constraint: "on" }\n```',
   '![遠端圖](https://evil.example/md.png)',
  ].join('\n\n');
  await page.route('**/api/courses/fixture/decks/deck/notes/1',route=>json(route,{markdown:diagram,meta,review:null}));
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.locator('.mermaid-block svg').first().waitFor();
  await page.waitForTimeout(1500);
  assert.deepEqual(remote,[]);
  // The label diagram renders; the image-shape one may fall back to source text once its image is blocked.
  assert.equal(await page.locator('.mermaid-block').count(),2);
  assert.equal(await page.locator('.mermaid-block img, .mermaid-block image').count(),0);
  console.log('PASS mermaid and markdown images never load remote URLs');
 }finally{await page.close();}
}
async function uploadBeforeLeave(browser, base) {
 const page=await browser.newPage({viewport:{width:1440,height:1000}});
 try {
  const state=await fixture(page);
  let release;
  const held=new Promise(resolve=>{release=resolve;});
  let uploads=0;
  await page.route('**/api/courses/fixture/decks/deck/assets',async route=>{uploads++;await held;await json(route,{path:'assets/late-0123456789.png'});});
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  const editor=page.locator('.cm-content');
  await editor.waitFor();
  await editor.evaluate(element=>{
   const data=new DataTransfer();data.items.add(new File([new Uint8Array([137,80,78,71])],'late.png',{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  });
  await page.getByText('圖片上傳中…').waitFor();
  await page.getByRole('button',{name:'下一頁'}).click();
  await page.getByRole('dialog').getByText('還有圖片在上傳').waitFor();
  await page.getByRole('button',{name:'儲存並離開',exact:true}).click();
  await page.getByText('等圖片上傳完成再儲存…').waitFor();
  assert.equal(state.requests.filter(r=>r.method==='PUT').length,0,'must not save while the upload is pending');
  assert(page.url().endsWith('/1'));
  release();
  await page.waitForURL('**/2');
  const puts=state.requests.filter(r=>r.method==='PUT');
  assert.equal(puts.length,1);
  const saved=JSON.parse(puts[0].body).markdown;
  assert(saved.includes('](assets/late-0123456789.png)'),saved);
  assert(!saved.includes('上傳中'),saved);
  // Discarding while an upload is pending cancels it; a late reply must not touch the next page's draft.
  await page.getByRole('button',{name:'上一頁'}).click();await page.waitForURL('**/1');
  let releaseSecond;
  const heldSecond=new Promise(resolve=>{releaseSecond=resolve;});
  await page.unroute('**/api/courses/fixture/decks/deck/assets');
  await page.route('**/api/courses/fixture/decks/deck/assets',async route=>{await heldSecond;await json(route,{path:'assets/stale-0123456789.png'}).catch(()=>{});});
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  await editor.evaluate(element=>{
   const data=new DataTransfer();data.items.add(new File([new Uint8Array([137,80,78,71])],'stale.png',{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  });
  await page.getByRole('button',{name:'下一頁'}).click();
  await page.getByRole('button',{name:'不儲存',exact:true}).click();await page.waitForURL('**/2');
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  await editor.waitFor();
  releaseSecond();
  await page.waitForTimeout(500);
  assert(!(await editor.innerText()).includes('stale-0123456789'),'stale upload must not edit the next note');
  assert.equal(state.requests.filter(r=>r.method==='PUT').length,1);
  console.log('PASS saving waits for pending image uploads; stale uploads never edit another note');
 }finally{await page.close();}
}
async function landscapeOverlays(browser, base) {
 const context=await browser.newContext({viewport:{width:844,height:390}});
 await context.addInitScript(()=>localStorage.setItem('marginalia:panes',JSON.stringify({slides:true,notes:true,agent:true})));
 const page=await context.newPage();
 try {
  await fixture(page);
  const many=['claude','codex-a','codex-b','codex-c'].map((id,i)=>({...account,id,provider:i?'codex':'claude',label:i?`帳號 ${i}`:'Claude',efforts:i?['low','medium','high']:['low','medium','high','xhigh','max'],models:i?[{id:'gpt-5',label:'gpt-5'}]:[{id:'opus',label:'Opus'},{id:'sonnet',label:'Sonnet'},{id:'haiku',label:'Haiku'}]}));
  await page.route('**/api/agents/accounts',route=>json(route,many));
  const inView=async(locator)=>{const box=await locator.boundingBox();return box&&box.y>=0&&box.y+box.height<=390;};
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.locator('aside[aria-label="AI 助教"] header button[aria-haspopup]').first().click();
  const manage=page.getByRole('button',{name:'管理帳號連線'});
  await manage.waitFor();
  const popup=page.locator('[role="dialog"]').filter({has:manage});
  const box=await popup.boundingBox();
  assert(box.y>=0&&box.y+box.height<=390,`model menu must fit the viewport: ${JSON.stringify(box)}`);
  await popup.evaluate(element=>{element.scrollTop=element.scrollHeight;});
  assert(await inView(manage),'管理帳號連線 must be reachable by scrolling the menu');
  await page.keyboard.press('Escape');
  await page.goto(base+'/c/fixture');
  await page.getByRole('button',{name:'產生筆記'}).click();
  const dialog=page.getByRole('dialog');
  await dialog.waitFor();
  await page.waitForTimeout(300);
  const dbox=await dialog.boundingBox();
  assert(dbox.y>=0&&dbox.y+dbox.height<=390,`dialog must fit the viewport: ${JSON.stringify(dbox)}`);
  assert(await inView(dialog.getByRole('button',{name:'關閉'})),'close button visible');
  await dialog.evaluate(element=>{element.scrollTop=element.scrollHeight;});
  assert(await inView(dialog.getByRole('button',{name:'開始產生'})),'start button reachable');
  console.log('PASS overlays fit a landscape phone (844×390)');
 }finally{await context.close();}
}
async function uploadCancelledByLayout(browser, base) {
 const context=await browser.newContext({viewport:{width:1440,height:1000}});
 await context.addInitScript(()=>localStorage.setItem('marginalia:panes',JSON.stringify({slides:true,notes:true,agent:false})));
 const page=await context.newPage();
 try {
  const state=await fixture(page);
  const holds=[];
  await page.route('**/api/courses/fixture/decks/deck/assets',async route=>{await new Promise(resolve=>holds.push(resolve));await json(route,{path:'assets/late-0123456789.png'}).catch(()=>{});});
  const editor=page.locator('.cm-content');
  const paste=()=>editor.evaluate(element=>{
   const data=new DataTransfer();data.items.add(new File([new Uint8Array([137,80,78,71])],'slow.png',{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  });
  const puts=()=>state.requests.filter(r=>r.method==='PUT').map(r=>JSON.parse(r.body).markdown);
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  await editor.fill('保留的文字');
  await editor.press('End');
  // A: collapse the notes pane while the image uploads, then reopen it.
  await paste();
  await page.getByText('圖片上傳中…').waitFor();
  await page.locator('body > div header').first().getByRole('button',{name:'筆記',exact:true}).click();
  await page.getByText('圖片上傳已取消').first().waitFor();
  await page.locator('body > div header').first().getByRole('button',{name:'筆記',exact:true}).click();
  await editor.waitFor();
  for(const release of holds.splice(0))release();
  await page.waitForTimeout(300);
  assert.equal(await editor.innerText(),'保留的文字','the placeholder is gone and the draft kept');
  await editor.press('Control+s');
  await page.getByText(/已儲存/).waitFor();
  assert.deepEqual(puts(),['保留的文字']);
  // B: cross the phone breakpoint while the image uploads.
  await editor.press('End');
  await paste();
  await page.getByText('圖片上傳中…').waitFor();
  await page.setViewportSize({width:390,height:844});
  await editor.waitFor();
  for(const release of holds.splice(0))release();
  await page.waitForTimeout(300);
  assert(!(await editor.innerText()).includes('上傳中'),'no placeholder after the layout change');
  await page.setViewportSize({width:1440,height:1000});
  await editor.waitFor();
  // C: a placeholder that somehow remains (typed, pasted as text) blocks saving.
  await editor.fill('有殘留 ![上傳中：x.png #9]()');
  await editor.press('Control+s');
  await page.getByText('還有沒上傳完成的圖片').waitFor();
  assert(puts().every(markdown=>!markdown.includes('上傳中')),JSON.stringify(puts()));
  console.log('PASS uploads cancelled by collapsing or resizing restore the draft; placeholders are never saved');
 }finally{await context.close();}
}
// Exam prep: setup, handout with slide images and editing, mock exam answering, 對答案 and repeat agent grading.
async function examFlow(browser, base) {
 const context=await browser.newContext({viewport:{width:1440,height:1000}});
 const page=await context.newPage();
 const errors=[], requests=[];
 page.on('pageerror',e=>errors.push(e.message));
 await page.route('**/fixture.svg',r=>r.fulfill({contentType:'image/svg+xml',body:image}));
 await page.route('**/files/fixture/generated/decks/deck/slides/*.webp',r=>r.fulfill({contentType:'image/svg+xml',body:image}));
 const exam={id:'midterm',title:'期中考',scope:{decks:['deck'],videos:[]},options:{minutes:30}};
 let sections=[{section:1,title:'行程與中斷',status:'generated',sources:['deck#1'],markdown:'> [!IMPORTANT]\n> ==中斷讓 CPU 先處理緊急事件==。\n\n![投影片一](slide:deck/1)\n\n![外部](https://example.com/x.png)'},
  {section:2,title:'記憶體管理',status:'generated',sources:[],markdown:'**Paging** 把記憶體切成固定大小。'}];
 const questions=[
  {id:'q1',type:'choice',origin:'past',prompt:'哪個會讓行程進入 waiting？',options:[{id:'A',text:'時間片用完'},{id:'B',text:'等待 I/O'}],answer:['B'],multiple:false,points:2,solution:'等待 I/O 時行程不能用 CPU。'},
  {id:'q2',type:'fill',origin:'new',prompt:'{{1}} 演算法可能造成 {{2}}。',blanks:[['SJF'],['starvation','飢餓']],points:4},
  {id:'q3',type:'short',origin:'new',prompt:'說明 context switch 的成本。',points:6,solution:'保存與載入 PCB。',rubric:[{point:'提到 PCB',points:6}]},
 ];
 const quiz={hash:'h1',questions};
 let attempt=null, gradings=0;
 await page.route('**/api/**',async route=>{
  const request=route.request(), path=new URL(request.url()).pathname, method=request.method();
  requests.push({path,method,body:request.postData()});
  if(path==='/api/courses/fixture')return json(route,course);
  if(path.endsWith('/alignment'))return json(route,{videos:{},segments:[]});
  if(path==='/api/courses/fixture/exams')return json(route,[{id:'midterm',title:'期中考',sectionCount:2,questionCount:3}]);
  if(path==='/api/courses/fixture/exams/midterm')return method==='PUT'?json(route,{...exam,...JSON.parse(request.postData())}):json(route,{exam,uploads:[{name:'past.png',kind:'image',size:10,url:'/fixture.svg'}],handout:sections.map(({markdown,...s})=>s),quiz:{questionCount:3,hash:'h1'}});
  if(path.endsWith('/midterm/handout'))return json(route,sections);
  const section=/\/handout\/(\d+)$/.exec(path);
  if(section){
   const n=Number(section[1]);
   if(method==='PUT'){const markdown=JSON.parse(request.postData()).markdown;sections=sections.map(s=>s.section===n?{...s,markdown,status:'edited'}:s);return json(route,{meta:{section:n,title:sections[n-1].title,status:'edited'}});}
   return json(route,{markdown:sections[n-1].markdown,meta:sections[n-1]});
  }
  if(path.endsWith('/decks/deck'))return json(route,{deck:course.decks[0],slides});
  if(path.endsWith('/quiz'))return json(route,quiz);
  if(path.endsWith('/midterm/attempts')){
   if(method==='GET')return json(route,[]);
   const answers=JSON.parse(request.postData()).answers;
   attempt={id:'a'.repeat(32),quizHash:'h1',submittedAt:meta.updatedAt,answers,gradings:{},
    results:{q1:{status:'correct',score:2,maxScore:2},q2:{status:'partial',score:2,maxScore:4},q3:{status:'pending',score:null,maxScore:6}},score:4,maxScore:12};
   return json(route,attempt);
  }
  if(/\/midterm\/attempts\/\w+$/.test(path))return json(route,attempt);
  if(path.endsWith('/grade')){
   const body=JSON.parse(request.postData());gradings++;
   const grading={id:`g${gradings}`,answer:body.answer,score:gradings===1?2:6,maxScore:6,verdict:gradings===1?'partial':'correct',summary:gradings===1?'少了 PCB':'完整',issues:gradings===1?[{quote:'要花時間',problem:'沒說花在哪裡',fix:'寫出保存 PCB'}]:[],missing:gradings===1?['提到 PCB']:[],createdAt:meta.updatedAt};
   attempt={...attempt,gradings:{q3:[...(attempt.gradings.q3??[]),grading]},results:{...attempt.results,q3:{status:grading.verdict,score:grading.score,maxScore:6}},score:4+grading.score};
   return json(route,{grading,attempt});
  }
  if(path==='/api/jobs'||path==='/api/trash')return json(route,[]);
  if(path.endsWith('/accounts'))return json(route,[account]);
  if(path.endsWith('/chats'))return json(route,[]);
  if(path==='/api/events')return route.fulfill({contentType:'text/event-stream',body:''});
  throw new Error(`Unhandled exam fixture: ${path}`);
 });
 try {
  await page.goto(base+'/c/fixture');
  await page.getByRole('heading',{name:'考前複習'}).waitFor();
  await page.getByRole('link',{name:/期中考/}).click();
  await page.waitForURL('**/exam/midterm/handout');
  await page.getByRole('heading',{name:/行程與中斷/}).waitFor();
  assert.equal(await page.locator('.prose-note img[alt="投影片一"]').getAttribute('src'),'/files/fixture/generated/decks/deck/slides/001.webp');
  assert.equal(await page.locator('.prose-note img[alt="外部"]').count(),0);
  assert.equal(await page.getByRole('navigation',{name:'目錄'}).getByRole('link').count(),2);
  // Edit a section with the note editor and save it.
  await page.getByRole('button',{name:'編輯',exact:true}).first().click();
  await page.locator('.cm-content').fill('改寫後的段落 ==重點==');
  // Switching tabs with an unsaved draft asks first; staying keeps the draft.
  await page.getByRole('link',{name:'模擬考',exact:true}).click();
  await page.getByRole('dialog').getByRole('button',{name:'繼續編輯'}).click();
  await page.waitForFunction(()=>document.querySelector('.cm-content')?.innerText.includes('改寫後的段落'));
  assert(page.url().endsWith('/handout'));
  await page.getByRole('button',{name:'完成',exact:true}).click();
  await page.locator('.cm-content').waitFor({state:'detached'});
  await page.getByText('改寫後的段落').waitFor();
  assert.equal(JSON.parse(requests.find(r=>r.method==='PUT'&&r.path.endsWith('/handout/1')).body).markdown,'改寫後的段落 ==重點==');
  if(process.env.WEB_SCREENSHOTS){fs.mkdirSync(process.env.WEB_SCREENSHOTS,{recursive:true});await page.screenshot({path:process.env.WEB_SCREENSHOTS+'/exam-handout.png'});}
  // Setup tab lists uploads and saves scope.
  await page.getByRole('link',{name:'準備',exact:true}).click();
  await page.getByText('past.png').waitFor();
  // Mock exam: answer, submit, check.
  await page.getByRole('link',{name:'模擬考',exact:true}).click();
  await page.getByText('哪個會讓行程進入 waiting？').waitFor();
  assert.equal(await page.getByText('等待 I/O 時行程不能用 CPU。').count(),0); // solutions hidden before checking
  await page.getByLabel(/等待 I\/O/).check();
  await page.getByRole('textbox',{name:'第 2 題的答案 (1)'}).fill('sjf');
  await page.getByRole('textbox',{name:'第 3 題的答案'}).fill('要花時間');
  await page.getByText('已作答 3 / 3').waitFor();
  await page.getByRole('button',{name:'交卷並對答案'}).click();
  await page.getByText('等待 I/O 時行程不能用 CPU。').waitFor();
  const submitted=JSON.parse(requests.find(r=>r.method==='POST'&&r.path.endsWith('/attempts')).body);
  assert.deepEqual(submitted.answers,{q1:['B'],q2:['sjf',''],q3:'要花時間'});assert.equal(submitted.quizHash,'h1');
  await page.getByRole('button',{name:'請 AI 批改'}).click();
  await page.getByText('沒說花在哪裡').waitFor();
  await page.getByLabel('改寫答案').fill('要保存與載入 PCB');
  await page.getByRole('button',{name:'再批改一次'}).click();
  await page.getByText('第 2 次批改').waitFor();
  assert.equal(await page.getByText('第 1 次批改').count(),1);
  assert.equal(JSON.parse(requests.filter(r=>r.path.endsWith('/grade')).at(-1).body).answer,'要保存與載入 PCB');
  await page.getByRole('button',{name:'只看錯題'}).click();
  assert.equal(await page.getByText('哪個會讓行程進入 waiting？').count(),0);
  await page.setViewportSize({width:375,height:812});
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),375);
  if(process.env.WEB_SCREENSHOTS)await page.screenshot({path:process.env.WEB_SCREENSHOTS+'/exam-quiz-mobile.png'});
  assert.deepEqual(errors,[]);
  console.log('PASS exam prep: handout slide images and editing, mock exam answers, 對答案, repeat agent grading, mobile width');
 } finally {await context.close();}
}
// The quiz is regenerated (another tab) while answering: submitting gets 409 and the page offers a fresh start.
async function examStaleQuiz(browser, base) {
 const context=await browser.newContext({viewport:{width:1440,height:1000}});
 const page=await context.newPage();
 const errors=[];
 page.on('pageerror',e=>errors.push(e.message));
 const question=(prompt,answer)=>({id:'q1',type:'choice',origin:'new',prompt,options:[{id:'A',text:'甲'},{id:'B',text:'乙'}],answer:[answer],points:2});
 let quiz={hash:'h1',questions:[question('舊題目','A')]};
 const posts=[];let saved=null;
 await page.route('**/api/**',async route=>{
  const request=route.request(), path=new URL(request.url()).pathname;
  if(/\/midterm\/attempts\/\w+$/.test(path))return json(route,saved);
  if(path==='/api/courses/fixture')return json(route,course);
  if(path==='/api/courses/fixture/exams/midterm')return json(route,{exam:{id:'midterm',title:'期中考',scope:{decks:[]}},uploads:[],handout:[],quiz:{questionCount:1,hash:quiz.hash}});
  if(path.endsWith('/quiz'))return json(route,quiz);
  if(path.endsWith('/midterm/attempts')){
   if(request.method()==='GET')return json(route,[]);
   const body=JSON.parse(request.postData());posts.push(body);
   if(body.quizHash!==quiz.hash)return route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'題目已重新產生，請重新載入題目後再作答'})});
   saved={id:'b'.repeat(32),quizHash:quiz.hash,questions:quiz.questions,submittedAt:meta.updatedAt,answers:body.answers,gradings:{},results:{q1:{status:'correct',score:2,maxScore:2}},score:2,maxScore:2};
   return json(route,saved);
  }
  if(path==='/api/jobs')return json(route,[]);
  if(path.endsWith('/accounts'))return json(route,[account]);
  if(path==='/api/events')return route.fulfill({contentType:'text/event-stream',body:''});
  throw new Error(`Unhandled stale fixture: ${path}`);
 });
 try {
  await page.goto(base+'/c/fixture/exam/midterm/quiz');
  await page.getByText('舊題目').waitFor();
  await page.getByLabel(/甲/).check();
  quiz={hash:'h2',questions:[question('新題目','B')]};
  await page.getByRole('button',{name:'交卷並對答案'}).click();
  await page.getByRole('alert').getByText(/重新產生/).waitFor();
  assert.equal(posts.at(-1).quizHash,'h1');
  assert.equal(await page.getByText('得分').count(),0); // nothing graded against the new questions
  await page.getByRole('button',{name:'載入新題目重新開始'}).click();
  await page.getByText('新題目').waitFor();
  assert.equal(await page.getByLabel(/甲/).isChecked(),false); // the old answers are not carried over
  await page.getByLabel(/乙/).check();
  await page.getByRole('button',{name:'交卷並對答案'}).click();
  await page.getByText('得分').waitFor();
  assert.equal(posts.at(-1).quizHash,'h2');
  assert.deepEqual(errors,[]);
  console.log('PASS exam prep: a quiz regenerated while answering is refused (409) and restarted on the new questions');
 } finally {await context.close();}
}
// What a reload, a failure or a wrong click must not cost the user.
async function nothingLost(browser, base) {
 const context=await browser.newContext({viewport:{width:1440,height:1000}});
 const page=await context.newPage();
 const errors=[];
 page.on('pageerror',e=>errors.push(e.message));
 page.on('dialog',dialog=>dialog.accept()); // the browser's own "leave this page?" on reload
 try {
  const state=await fixture(page);
  // Unsaved text comes back after a reload, and discarding it really discards it.
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  const editor=page.locator('.cm-content');
  await editor.fill('還沒儲存就重新載入');
  await page.waitForFunction(()=>Object.keys(localStorage).some(k=>k.startsWith('marginalia:draft:')));
  await page.reload();
  await page.getByText('已還原上次沒儲存的修改').waitFor();
  assert.equal(await editor.innerText(),'還沒儲存就重新載入');
  await page.getByRole('button',{name:'放棄修改'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'放棄修改'}).click();
  await page.reload();
  await page.locator(NOTES+' .timestamp').first().waitFor();
  assert.equal(await editor.count(),0);
  // A page past the end opens the last one.
  await page.goto(base+'/c/fixture/d/deck/99');await page.waitForURL('**/2');
  await page.getByText('第二頁原始筆記').waitFor();
  // The page is remembered on the course page.
  await page.goto(base+'/c/fixture');
  await page.getByText('上次讀到第 2 頁').waitFor();
  // A job outlives a reload, can be cancelled, and a failed one says why and can be tried again.
  await page.getByRole('button',{name:'產生筆記'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'開始產生'}).click();
  await page.getByText('正在產生筆記',{exact:true}).waitFor();
  await page.reload();
  await page.getByText('正在產生筆記',{exact:true}).waitFor();
  assert(await page.getByRole('button',{name:'產生筆記'}).isDisabled());
  await page.getByRole('button',{name:'取消',exact:true}).click();
  await page.getByText('已取消產生筆記').waitFor();
  Object.assign(state.job,{state:'failed',error:'可能是額度用完了'});
  await page.reload();
  await page.getByText('可能是額度用完了').waitFor();
  Object.assign(state.job,{id:'job-2',state:'running',error:undefined});
  await page.getByRole('button',{name:'再試一次'}).click();
  await page.getByText('正在產生筆記',{exact:true}).waitFor();
  assert.equal(state.started.length,2);
  // Files the server turned away are named, with the reason.
  await page.route('**/upload',route=>json(route,{saved:[],rejected:[{name:'notes.xyz',reason:'不支援這種檔案'}]}));
  await page.locator('input[type=file]').setInputFiles({name:'notes.xyz',mimeType:'text/plain',buffer:Buffer.from('x')});
  await page.getByText('notes.xyz：不支援這種檔案').waitFor();
  // Deleting asks, then offers to undo.
  const calls=[];
  await page.route('**/api/courses/fixture/decks/deck',route=>{calls.push(route.request().method());return json(route,{trash:'t1'});});
  await page.route('**/api/trash/t1/restore',route=>{calls.push('restore');return json(route,{kind:'deck'});});
  await page.getByRole('button',{name:'「測試簡報」的更多動作'}).click();
  await page.getByRole('menuitem',{name:'刪除'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'刪除',exact:true}).click();
  await page.getByRole('button',{name:'復原'}).click();
  await page.getByText('已復原「測試簡報」').waitFor();
  assert.deepEqual(calls,['DELETE','restore']);
  await page.unroute('**/api/courses/fixture/decks/deck');
  // A failed read offers another try in place.
  let fail=true;
  await page.route('**/decks/deck/notes/1',route=>fail?route.abort():json(route,{markdown:'讀到了',meta,review:null}));
  await page.goto(base+'/c/fixture/d/deck/1');
  await page.getByText('讀不到這頁筆記').waitFor();
  await page.getByText(/連不上 Marginalia/).waitFor();
  fail=false;
  await page.getByRole('button',{name:'再試一次'}).click();
  await page.getByText('讀到了',{exact:true}).waitFor();
  assert.deepEqual(errors,[]);
  console.log('PASS drafts, places and jobs survive a reload; failures can be retried; deletion can be undone');
 } finally {await context.close();}
}
async function readerAndCourse(browser) {
 const errors=[];
  const context=await browser.newContext({viewport:{width:1440,height:1000}});
  await context.addInitScript(()=>localStorage.setItem('marginalia:panes',JSON.stringify({slides:true,notes:true,agent:true})));
  const page=await context.newPage();
  page.on('pageerror',e=>errors.push(e.message));
  const state=await fixture(page);
  await page.goto(local+'/c/fixture/d/deck/1');
  await page.locator(NOTES+' .timestamp').first().waitFor();
  assert.equal(await page.locator('section[aria-label="投影片"] img[alt^="第 1 頁"]').getAttribute('src'),'/fixture.svg');
  assert.equal(await page.locator(NOTES+' a[href^="mailto:"]').count(),0);
  assert.equal(await page.locator(NOTES+' script,'+NOTES+' .prose-note img').count(),0);
  assert.equal(await page.evaluate(()=>window.injected),undefined);
  // Review records render as cards, never as JSON.
  await page.getByRole('tab',{name:/筆記檢查/}).click();
  await page.getByText('時間點對不上老師講的內容').waitFor();
  await page.getByText('需要修正',{exact:true}).waitFor();
  await page.getByText('已自動修正 1 項').waitFor();
  assert(!(await page.locator(NOTES).innerText()).includes('"findings"'));
  await page.getByRole('tab',{name:'筆記',exact:true}).click();
  // Draft protection.
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  const editor=page.locator('.cm-content');
  await editor.fill('尚未儲存的草稿');
  await page.getByText('有尚未儲存的修改').waitFor();
  await editor.press('ArrowRight');assert(page.url().endsWith('/1'));
  await page.getByRole('button',{name:'下一頁'}).click();
  await page.getByRole('dialog').waitFor();
  await page.getByRole('button',{name:'繼續編輯'}).click();
  await page.getByRole('dialog').waitFor({state:'hidden'});
  assert.equal(await editor.innerText(),'尚未儲存的草稿');
  // Pasting an image uploads it and inserts the assets/ path.
  await editor.evaluate(element=>{
   const data=new DataTransfer();data.items.add(new File([new Uint8Array([137,80,78,71])],'pasted.png',{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  });
  await page.waitForFunction(()=>document.querySelector('.cm-content')?.innerText.includes('](assets/pasted-0123456789.png)'));
  await editor.press('Control+s');
  await page.getByText('儲存中…').waitFor();
  await page.getByText(/已儲存/).waitFor();
  assert(JSON.parse(state.requests.find(r=>r.method==='PUT').body).markdown.startsWith('尚未儲存的草稿'));
  await page.getByRole('button',{name:'完成',exact:true}).click();
  await page.getByText('你改過',{exact:true}).waitFor();
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  await editor.fill(markdown);
  await page.getByRole('button',{name:'儲存',exact:true}).click();
  await page.getByText(/已儲存/).waitFor();
  await page.getByRole('button',{name:'完成',exact:true}).click();
  await page.locator(NOTES+' button.timestamp').first().click();
  assert((await page.locator('video').getAttribute('src')).endsWith('/files/fixture/materials/test.mp4'));
  await page.getByRole('button',{name:'關閉播放器'}).click();
  // Region must use fractional coordinates relative to the displayed image.
  const bounds=await page.locator('section[aria-label="投影片"] img[alt^="第 1 頁"]').boundingBox();
  await page.mouse.move(bounds.x+bounds.width*.2,bounds.y+bounds.height*.2);await page.mouse.down();
  await page.mouse.move(bounds.x+bounds.width*.6,bounds.y+bounds.height*.6);await page.mouse.up();
  await page.getByText('投影片框選範圍').waitFor();
  await page.getByRole('button',{name:'口試練習',exact:true}).click();
  await page.getByLabel('輸入問題').fill('測試區域');
  await page.getByRole('button',{name:'送出',exact:true}).click();
  await page.getByText('合成串流回覆',{exact:true}).waitFor();
  const chat=JSON.parse(state.requests.find(r=>r.path==='/api/agents/chat').body);
  assert.equal(chat.mode,'interview');assert.equal(chat.context.deck,'deck');assert.equal(chat.context.slide,1);
  assert(Math.abs(chat.context.region.x-.2)<.01);assert(Math.abs(chat.context.region.w-.4)<.01);
  await page.getByRole('button',{name:'下一頁'}).click();await page.waitForURL('**/2');
  await page.locator(NOTES).getByText('第二頁原始筆記',{exact:true}).waitFor();
  await page.getByText('合成串流回覆',{exact:true}).waitFor();
  await page.getByRole('button',{name:'編輯',exact:true}).click();
  await editor.fill('應被放棄的第二頁草稿');
  await page.getByText('有尚未儲存的修改').waitFor();
  assert(await page.evaluate(()=>{const event=new Event('beforeunload',{cancelable:true});window.dispatchEvent(event);return event.defaultPrevented;}));
  await page.getByRole('button',{name:'上一頁'}).click();
  await page.getByRole('dialog').waitFor();
  await page.getByRole('button',{name:'不儲存',exact:true}).click();await page.waitForURL('**/1');
  await page.locator(NOTES+' .timestamp').first().waitFor();
  if(process.env.WEB_SCREENSHOTS){fs.mkdirSync(process.env.WEB_SCREENSHOTS,{recursive:true});await page.waitForTimeout(4500);await page.screenshot({path:process.env.WEB_SCREENSHOTS+'/reader-desktop.png'});}
  await page.setViewportSize({width:375,height:812});
  await page.getByRole('tab',{name:'筆記',exact:true}).first().click();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),375);
  if(process.env.WEB_SCREENSHOTS){await page.waitForTimeout(600);await page.screenshot({path:process.env.WEB_SCREENSHOTS+'/reader-mobile.png'});}
  // Selecting note text offers 問助教, which carries the selection into the chat.
  await page.locator(NOTES+' .prose-note h1').evaluate(element=>{
   const range=document.createRange();range.selectNodeContents(element);
   const selection=window.getSelection();selection.removeAllRanges();selection.addRange(range);
  });
  await page.getByRole('button',{name:'問助教'}).click();
  await page.getByLabel('輸入問題').fill('測試選取文字');
  await page.getByRole('button',{name:'送出',exact:true}).click();
  await page.waitForFunction(()=>document.querySelectorAll('.prose-chat').length===2&&!!document.querySelector('[aria-label="送出"]'));
  const selectionChat=JSON.parse(state.requests.filter(r=>r.path==='/api/agents/chat').at(-1).body);
  assert.deepEqual(selectionChat.context.selection,{text:'合成筆記',source:'note'});
  await page.getByRole('link',{name:`回到「${info.title}」`}).click();
  await page.getByRole('heading',{name:info.title,exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),375);
  await page.locator('input[type=file]').setInputFiles({name:'tiny.pdf',mimeType:'application/pdf',buffer:Buffer.from('%PDF fixture')});
  await page.getByText('已匯入 1 個檔案',{exact:true}).waitFor();
  const upload=state.requests.find(r=>r.path.endsWith('/upload'));
  assert(upload.headers['content-type'].includes('multipart/form-data; boundary='));assert(upload.body.includes('name="files"'));
  await page.getByRole('button',{name:'重新掃描資料夾'}).click();await page.getByText('已重新掃描資料夾',{exact:true}).waitFor();
  await page.getByRole('button',{name:'產生筆記'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'開始產生'}).click();
  // One live stream per page; closed ones belong to pages already left.
  await page.getByText('正在產生筆記',{exact:true}).waitFor();
  const emit=(name,body)=>page.evaluate(([name,body])=>window.sources.filter(s=>!s.closed).forEach(s=>s.emit(name,body)),[name,body]);
  assert.equal(await page.evaluate(()=>window.sources.filter(s=>!s.closed).length),1);
  await emit('job',{...state.job,progress:.5,message:'對齊影片：測試影片'});
  await page.getByText('50%').waitFor();
  assert.deepEqual(state.started[0].decks,['deck']);
  const reads=state.jobReads();
  Object.assign(state.job,{progress:1,state:'done',message:'已完成'});
  await emit('open',{}); // a reconnect reads the list, so an event missed while offline is not lost
  await page.getByText('產生筆記完成',{exact:true}).waitFor();assert(state.jobReads()>reads);
  await context.close();
  assert.deepEqual(errors,[]);
  console.log('PASS reader and course page: contracts, draft protection, review cards, image paste, real images/video source, region/chat SSE, upload/scan, stable job SSE/reconnect, mobile overflow, URL sanitization');
}
const openPage=async(browser,options={})=>{
 const context=await browser.newContext({viewport:{width:1440,height:1000},...options});
 const errors=[];
 const page=async()=>{
  const opened=await context.newPage();
  opened.on('pageerror',e=>errors.push(e.message));
  opened.on('dialog',dialog=>dialog.accept());
  return opened;
 };
 return {context,errors,page};
};
const reader='/c/fixture/d/deck/1';
const edit=async(page,text)=>{
 await page.getByRole('button',{name:'編輯',exact:true}).click();
 await page.locator('.cm-content').fill(text);
};
// Two tabs on one note: neither may replace the other's text without the user choosing.
async function twoTabs(browser, base) {
 const {context,errors,page}=await openPage(browser);
 try {
  const store={...noteStore(),delay:0};
  const one=await page(), two=await page();
  await fixture(one,store);await fixture(two,store);
  await one.goto(base+reader);
  await edit(one,'共同的一行\n甲分頁寫的');
  await two.goto(base+reader);
  await two.locator(NOTES+' .timestamp').first().waitFor();
  await two.waitForTimeout(400);
  assert.equal(await two.locator('.cm-content').count(),0); // the other tab's draft is its own business
  await edit(two,'共同的一行\n乙分頁寫的');
  await two.getByRole('button',{name:'儲存',exact:true}).click();
  await two.getByText(/已儲存/).waitFor();
  const conflict=one.getByRole('dialog',{name:'這份內容在別的地方改過了'});
  const save=()=>one.getByRole('button',{name:'儲存',exact:true}).click();
  await save();await conflict.waitFor();
  assert.equal(store.note.markdown,'共同的一行\n乙分頁寫的');
  assert((await conflict.getByRole('region',{name:'你正在編輯的'}).innerText()).includes('甲分頁寫的'));
  assert((await conflict.getByRole('region',{name:'已經儲存的'}).innerText()).includes('乙分頁寫的'));
  // Closing the question decides nothing, and a reload does not decide it either.
  await one.keyboard.press('Escape');await conflict.waitFor({state:'hidden'});
  await one.reload();
  await one.getByText('儲存時可以選要留哪一份').waitFor();
  assert((await one.locator('.cm-content').innerText()).includes('甲分頁寫的'));
  await save();
  await conflict.getByRole('button',{name:'兩份都放進編輯器'}).click();
  await one.waitForFunction(()=>/甲分頁寫的[^]*乙分頁寫的/.test(document.querySelector('.cm-content')?.innerText));
  await save();await one.getByText(/已儲存/).waitFor();
  assert(/甲分頁寫的[^]*乙分頁寫的/.test(store.note.markdown));
  // The saved one wins, and then the user changes their mind.
  await two.locator('.cm-content').fill('乙的第二版');
  await two.getByRole('button',{name:'儲存',exact:true}).click();
  const other=two.getByRole('dialog',{name:'這份內容在別的地方改過了'});
  await other.getByRole('button',{name:'用已儲存的'}).click();
  await two.locator(NOTES+' .prose-note').getByText('甲分頁寫的').waitFor();
  assert(!store.note.markdown.includes('乙的第二版'));
  await two.getByRole('button',{name:'換回我的'}).click();
  await two.waitForFunction(()=>document.querySelector('.cm-content')?.innerText==='乙的第二版');
  await two.getByRole('button',{name:'儲存',exact:true}).click();
  await two.getByText(/已儲存/).waitFor();
  assert.equal(store.note.markdown,'乙的第二版');
  // Mine wins.
  await one.locator('.cm-content').fill('甲的最後一版');
  await save();
  await conflict.getByRole('button',{name:'用我的'}).click();
  await one.getByText(/已儲存/).waitFor();
  assert.equal(store.note.markdown,'甲的最後一版');
  // A tab that is gone leaves its draft to whoever opens the page next.
  await edit(two,'').catch(()=>{});
  await two.locator('.cm-content').fill('分頁關掉前打的');
  await two.close();
  const three=await page();await fixture(three,store);
  await three.goto(base+reader);
  await three.getByText('已還原上次沒儲存的修改').waitFor();
  assert.equal(await three.locator('.cm-content').innerText(),'分頁關掉前打的');
  assert.deepEqual(errors,[]);
  console.log('PASS two tabs: separate drafts, a refused save shows both versions, each choice keeps what it says');
 } finally {await context.close();}
}
// The rules in lib/drafts.ts, in real tabs with real browser locks.
async function draftRules(browser, base) {
 const {context,errors,page}=await openPage(browser);
 const text=tab=>tab.locator('.cm-content').innerText();
 const restored=tab=>tab.getByText('已還原上次沒儲存的修改').waitFor();
 const draftsOf=tab=>tab.evaluate(()=>Object.entries(localStorage).filter(([key])=>key.startsWith('marginalia:draft:')).map(([,value])=>JSON.parse(value).markdown));
 try {
  const store={...noteStore(),delay:0};
  const one=await page();await fixture(one,store);
  await one.goto(base+reader);await edit(one,'甲還開著');
  // Another tab opens the page while this one is too busy to answer anything, and its first read (StrictMode reads
  // twice) comes back after that read was given up. Neither may take the text away from the tab it is typed in.
  const two=await page();await fixture(two,store);
  let first=true,late;const answered=new Promise(resolve=>{late=resolve;});
  await two.route('**/notes/1',async route=>{
   if(first&&route.request().method()==='GET'){
    first=false;await new Promise(resolve=>setTimeout(resolve,500));
    void one.evaluate(()=>{const from=performance.now();while(performance.now()-from<800);});
    await new Promise(resolve=>setTimeout(resolve,50));
    await route.fallback();return late();
   }
   return route.fallback();
  });
  await two.goto(base+reader);await answered;await two.waitForTimeout(300);
  assert.equal(await two.locator('.cm-content').count(),0);
  assert.deepEqual(await draftsOf(two),['甲還開著']);
  await one.reload();await restored(one);assert.equal(await text(one),'甲還開著');
  // Closing the tab hands it over.
  await one.close();
  await two.reload();await restored(two);assert.equal(await text(two),'甲還開著');
  // Giving up a text and then writing something newer: the offer to bring the old one back is gone.
  store.note={...store.note,markdown:'別人存的',version:'other'};
  const save=()=>two.getByRole('button',{name:'儲存',exact:true}).click();
  const undo=two.getByRole('button',{name:'換回我的'});
  await save();await two.getByRole('button',{name:'用已儲存的'}).click();await undo.waitFor();
  await edit(two,'更新的內容');
  await undo.waitFor({state:'detached'});
  assert.equal(await text(two),'更新的內容');assert.deepEqual(await draftsOf(two),['更新的內容']);
  // The tab goes away while an image replaces selected text: that text is still in the draft.
  await two.route('**/decks/deck/assets',()=>{}); // never answered
  await two.locator('.cm-content').fill('公式 $$x$$ 選到的字');
  await two.locator('.cm-content').press('Control+a');
  await two.locator('.cm-content').evaluate(element=>{
   const data=new DataTransfer();data.items.add(new File([new Uint8Array([137,80,78,71])],'slow.png',{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  });
  await two.getByText('圖片上傳中…').waitFor();
  assert((await text(two)).includes('上傳中'));
  await two.close();
  const three=await page();await fixture(three,store);
  await three.goto(base+reader);await restored(three);
  assert.equal(await text(three),'公式 $$x$$ 選到的字');
  // Another course that took over the name has nothing to do with it.
  const other=await page();await fixture(other,store);
  await other.route('**/api/courses/fixture',route=>json(route,{...course,info:{...info,uid:'uid-another'}}));
  await three.close();await other.goto(base+reader);
  await other.getByText('別人存的').waitFor();await other.waitForTimeout(300);
  assert.equal(await other.locator('.cm-content').count(),0);
  assert.deepEqual(await draftsOf(other),['公式 $$x$$ 選到的字']);
  assert.deepEqual(errors,[]);
 } finally {await context.close();}
 // Plain http from another device: no locks, so nobody can tell whether the tab is still open.
 const plain=await openPage(browser);
 try {
  await plain.context.addInitScript(()=>Object.defineProperty(navigator,'locks',{value:undefined}));
  const store={...noteStore(),delay:0};
  const one=await plain.page(), two=await plain.page();
  await fixture(one,store);await fixture(two,store);
  await one.goto(base+reader);await edit(one,'沒有鎖的分頁');
  await two.goto(base+reader);
  await two.getByText('這裡有還沒儲存的修改').waitFor();
  assert.equal(await two.locator('.cm-content').count(),0);
  await two.getByRole('button',{name:'在這裡接著改'}).click();
  await two.waitForFunction(()=>document.querySelector('.cm-content')?.innerText==='沒有鎖的分頁');
  assert.equal(await one.locator('.cm-content').innerText(),'沒有鎖的分頁');
  await two.locator('.cm-content').fill('接手後改過的');
  await two.getByRole('button',{name:'儲存',exact:true}).click();
  await two.getByText(/已儲存/).waitFor();
  // The first tab was open after all: its text is stored again, and saving it asks.
  await one.waitForFunction(()=>Object.keys(localStorage).some(key=>key.startsWith('marginalia:draft:')));
  assert.deepEqual(await draftsOf(two),['沒有鎖的分頁']);
  await one.getByRole('button',{name:'儲存',exact:true}).click();
  await one.getByRole('dialog',{name:'這份內容在別的地方改過了'}).getByText('接手後改過的').waitFor();
  assert.deepEqual(plain.errors,[]);
 } finally {await plain.context.close();}
 console.log('PASS drafts: busy and closed tabs, a late read, an unfinished image, a newer text, a reused course name, no browser locks');
}
// Text an image was put in place of comes back whatever happens to the image: put over another one that is still
// uploading, failing in any order, cut through, undone, or left behind with the tab.
async function imageInserts(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 const original='沒存過的第一行\n第二行 $$x$$';
 try {
  const page=await newPage();const state=await fixture(page);state.store.delay=0;
  let held=[];
  await page.route('**/decks/deck/assets',route=>{held.push(ok=>ok?json(route,{path:`assets/${ok}-0123456789.png`}):route.fulfill({status:500,contentType:'application/json',body:JSON.stringify({detail:'合成的上傳失敗'})}));});
  const content=page.locator('.cm-content');
  const text=async()=>(await content.locator('.cm-line').allInnerTexts()).map(line=>line.replace(/\n$/,'')).join('\n');
  const draft=()=>page.evaluate(()=>{const key=Object.keys(localStorage).find(name=>name.startsWith('marginalia:draft:'));return key?JSON.parse(localStorage.getItem(key)).markdown:null;});
  const paste=(...names)=>content.evaluate((element,names)=>{
   const data=new DataTransfer();for(const name of names)data.items.add(new File([new Uint8Array([137,80,78,71])],name,{type:'image/png'}));
   element.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
  },names);
  const uploading=async count=>{for(const from=Date.now();held.length<count;){assert(Date.now()-from<5000,'upload did not start');await page.waitForTimeout(20);}};
  const start=async(value=original)=>{held=[];await content.fill(value);await content.press('Control+a');await paste('first.png');await uploading(1);};
  const over=async()=>{await content.press('Control+a');await paste('second.png');await uploading(2);};
  const settled=async()=>{await page.getByText('圖片上傳中…').waitFor({state:'detached'});await page.waitForTimeout(50);assert(!(await text()).includes('上傳中'),await text());assert(!(await draft())?.includes('上傳中'));};
  await page.goto(base+reader);await edit(page,'');
  // Both fail, in either order; one of them arrives.
  for(const order of [[0,1],[1,0]]){
   await start();await over();assert.equal(await draft(),original);
   for(const index of order){held[index](null);await page.waitForTimeout(80);assert(!(await draft())?.includes('上傳中'));}
   await settled();assert.equal(await text(),original);assert.equal(await draft(),original);
  }
  await start();await over();held[1]('two');await page.waitForTimeout(80);held[0]('one');await settled();
  assert.equal(await text(),'![second](assets/two-0123456789.png)');
  // Selecting only a part of the placeholder and typing cannot break it apart.
  await start();
  await content.evaluate(element=>{const line=element.querySelector('.cm-line');const walk=document.createTreeWalker(line,NodeFilter.SHOW_TEXT);const node=walk.nextNode();getSelection().setBaseAndExtent(node,Math.min(3,node.length),line,line.childNodes.length);});
  await page.waitForTimeout(100);await page.keyboard.type('X');
  assert(!(await draft()).includes('上傳中')&&(await draft()).includes(original),await draft());
  held[0](null);await settled();assert((await text()).includes(original));
  // Undo after the image arrived goes back to the text, not to a placeholder nothing will ever fill; redo to the image.
  await start();held[0]('one');await settled();
  await page.waitForTimeout(600);await content.press('Control+z');await page.waitForTimeout(50);
  assert.equal(await text(),original);assert.equal(await draft(),original);
  await content.press('Control+Shift+Z');await page.waitForTimeout(50);
  assert.equal(await text(),'![first](assets/one-0123456789.png)');
  // What was typed while it uploaded is undone on its own, not together with the image.
  held=[];await content.fill('標題');await content.press('Control+End');await paste('slow.png');await uploading(1);
  await page.keyboard.type('第一段');await page.waitForTimeout(1100);await page.keyboard.type('第二段');
  held[0]('slow');await settled();
  const picture='標題![slow](assets/slow-0123456789.png)';
  await page.keyboard.type('接著打');assert.equal(await text(),picture+'第一段第二段接著打');
  for(const left of ['第一段第二段','第一段','']){await content.press('Control+z');assert.equal(await text(),picture+left);assert.equal(await draft(),picture+left);}
  await content.press('Control+z');assert.equal(await text(),'標題');
  for(const back of ['','第一段','第一段第二段','第一段第二段接著打']){await content.press('Control+Shift+Z');assert.equal(await text(),picture+back);}
  // Undone while uploading, redone after it arrived.
  await start();await content.press('Control+z');assert.equal(await text(),original);
  held[0]('one');await settled();await content.press('Control+Shift+Z');await page.waitForTimeout(50);
  assert.equal(await text(),'![first](assets/one-0123456789.png)');
  // Two files at once become two images.
  held=[];await content.fill('兩張：');await content.press('End');await paste('a.png','b.png');
  await uploading(1);held[0]('a');await uploading(2);held[1]('b');await settled();
  assert.equal(await text(),'兩張：![a](assets/a-0123456789.png)![b](assets/b-0123456789.png)');
  // The first of two is undone while it uploads: the second goes where they were pasted, not over what is selected now.
  held=[];await content.fill('原本的段落');await content.press('Control+End');await paste('a.png','b.png');
  await uploading(1);await content.press('Control+z');assert.equal(await text(),'原本的段落');
  await content.press('Control+a');held[0]('a');await uploading(2);held[1]('b');await settled();
  assert.equal(await text(),'原本的段落![b](assets/b-0123456789.png)');
  // The tab goes away.
  await start();await over();await page.close();
  const next=await newPage();await fixture(next,state.store);await next.goto(base+reader);
  await next.getByText('已還原上次沒儲存的修改').waitFor();
  assert.equal(await next.locator('.cm-content').innerText(),original);
  assert.deepEqual(errors,[]);
  console.log('PASS images: over one another, failing in any order, cut through, undone, two at once, a closed tab');
 } finally {await context.close();}
}
// A recording that had a public address and was deleted (or moved) must not keep the course from being exported.
async function exportWithoutVideo(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 try {
  const page=await newPage();const state=await fixture(page);
  const gone={'video-gone':'https://example.com/synthetic-02.mp4'},puts=[];
  const videos=[{id:'video-b',title:'測試影片'}];
  state.store.export={...exportInfo,contents:{...exportInfo.contents,videos}};
  // As on the server: the address of a video the course does not have is not part of what is agreed to.
  await page.route('**/fixture/jobs',route=>{
   const {options}=JSON.parse(route.request().postData());
   return Object.keys(options.videoUrls).every(id=>videos.some(video=>video.id===id))?route.fallback():route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'課程內容在確認之後有變動'})});
  });
  await page.route('**/api/courses/fixture',route=>{
   if(route.request().method()==='PUT'){puts.push(JSON.parse(route.request().postData()));return json(route,info);}
   return json(route,{...course,decks:[{...course.decks[0],rendered:true}],info:{...info,videoUrls:{...info.videoUrls,...gone}}});
  });
  await page.goto(base+'/c/fixture');
  await page.getByRole('button',{name:'課程的更多動作'}).click();
  await page.getByRole('menuitem',{name:'匯出網站'}).click();
  const dialog=page.getByRole('dialog',{name:'匯出網站'});
  await dialog.getByLabel('測試影片').fill('https://example.com/new.mp4');
  await dialog.getByRole('button',{name:'開始匯出'}).click();
  await dialog.waitFor({state:'hidden',timeout:5000});
  assert.deepEqual(state.started.at(-1).options.videoUrls,{'video-b':'https://example.com/new.mp4'});
  assert.deepEqual(puts,[{videoUrls:{'video-b':'https://example.com/new.mp4',...gone}}]); // for when it is restored
  assert.deepEqual(errors,[]);
  console.log('PASS export after a recording with a public address was deleted; its address is kept for a restore');
 } finally {await context.close();}
}
// Pause the next response until the test has interacted with the page in its pending state.
async function holdResponse(page,url) {
 let send;
 const waiting=new Promise(resolve=>{send=resolve;});
 await page.route(url,async route=>json(route,await waiting),{times:1});
 return send;
}
// Recording pages: questions are asked in the page, everything works by keyboard and fits a phone.
async function recordingPages(browser, base) {
 for(const options of [{},{viewport:{width:375,height:667},hasTouch:true,isMobile:true}]){
  const {context,errors,page:newPage}=await openPage(browser,options);
  try {
   const page=await newPage();await fixture(page);
   const id='a'.repeat(32), calls=[];
   const item={id,course:'fixture',title:'第一次討論',kind:'audio',format:'webm',createdAt:meta.updatedAt,state:'ready',nextChunk:3,bytes:10,job:null,video:'rec-'+id,mediaUrl:null};
   let items=[item,{...item,id:'b'.repeat(32),title:'失敗的錄製',state:'failed',job:'job-1'}];
   let people=[{id:'p1',name:'測試講師',createdAt:meta.updatedAt,samples:1},{id:'p2',name:'測試學生',createdAt:meta.updatedAt,samples:1}];
   const result={speakers:[{id:'s1',name:'說話者 1',role:'老師',roleInferred:true,match:'uncertain',suggestion:'測試講師',voiceprint:null,canEnroll:true}],segments:[{start:1,end:3,text:'合成發言',speaker:'s1',uncertain:null}]};
   let down=true;
   await page.route('**/api/recordings**',route=>{
    const request=route.request(),path=new URL(request.url()).pathname;
    if(request.method()!=='GET')calls.push([request.method(),path,request.postData()]);
    if(request.method()==='DELETE'){items=items.slice(1);return route.fulfill({status:204});}
    if(path.endsWith('/recordings')){if(down)return route.fulfill({status:500,contentType:'application/json',body:JSON.stringify({detail:'讀取失敗'})});return json(route,items);}
    if(path.endsWith('/result')||path.includes('/speakers/'))return json(route,result);
    if(path.endsWith('/finish'))return json(route,{...items.at(-1),state:'processing'});
    return json(route,items.find(entry=>path.endsWith(entry.id)));
   });
   await page.route('**/api/jobs/job-1',route=>json(route,{id:'job-1',kind:'recording',state:'failed',progress:0,error:'合成的失敗原因'}));
   await page.route('**/api/voiceprints**',route=>{
    const request=route.request();
    if(request.method()==='GET')return json(route,people);
    calls.push([request.method(),new URL(request.url()).pathname,request.postData()]);people=people.slice(1);
    return route.fulfill({status:204});
   });
   const fits=async()=>{
    assert.equal(await page.locator('main').count(),1);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth),0);
   };
   await page.goto(base+'/record');
   await page.getByRole('alert').getByText('讀取失敗').waitFor();
   down=false;await page.getByRole('button',{name:'再試一次'}).click();
   await page.getByText('第一次討論').waitFor();await fits();
   assert.equal(await page.title(),'錄製 - Marginalia');
   if(options.isMobile)for(const box of await page.locator('main select, main input, main button, main a').evaluateAll(all=>all.map(node=>node.getBoundingClientRect().height)))assert(box>=40,`touch target ${box}`);
   // Two recordings with parts only this browser has can be told apart, in the list and before one is cleared.
   await page.evaluate(()=>new Promise((resolve,reject)=>{
    const opening=indexedDB.open('marginalia-recordings');opening.onerror=reject;
    opening.onsuccess=()=>{const tx=opening.result.transaction('parts','readwrite');for(const id of ['c','d'])tx.objectStore('parts').put({id:id.repeat(32),index:1,blob:new Blob(['x'])});tx.oncomplete=()=>{opening.result.close();resolve();};};
   }));
   await page.reload();
   for(const code of ['c','d'].map(letter=>letter.repeat(8))){
    const row=page.locator('main div').filter({hasText:`錄製 ${code}`}).filter({has:page.getByRole('button',{name:'清除本機分段'})}).last();
    await row.getByRole('button',{name:'清除本機分段'}).click();
    const clear=page.getByRole('dialog',{name:new RegExp(code)});
    await clear.getByRole('button',{name:'清除',exact:true}).click();await row.waitFor({state:'detached'});
   }
   // Cancelling deletes nothing; the keyboard is enough for both answers, and focus comes back.
   const remove=page.getByRole('button',{name:'刪除「第一次討論」'}), question=page.getByRole('dialog',{name:'刪除「第一次討論」？'});
   await remove.focus();await page.keyboard.press('Enter');await question.waitFor();
   await page.keyboard.press('Escape');await question.waitFor({state:'hidden'});
   assert.deepEqual(calls,[]);
   await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='刪除「第一次討論」');
   await page.keyboard.press('Enter');await question.getByRole('button',{name:'刪除',exact:true}).focus();await page.keyboard.press('Enter');
   await page.getByText('已刪除「第一次討論」').waitFor();
   assert.deepEqual(calls.splice(0).map(call=>call.slice(0,2)),[['DELETE','/api/recordings/'+id]]);
   await page.getByRole('link',{name:'處理失敗，查看原因'}).click();
   await page.getByText('合成的失敗原因').waitFor();await fits();
   assert.equal(await page.title(),'失敗的錄製 - Marginalia');
   await Promise.all([page.waitForResponse('**/finish'),page.getByRole('button',{name:'重新處理'}).click()]);
   assert.deepEqual(calls.splice(0),[['POST','/api/recordings/'+'b'.repeat(32)+'/finish','{"chunks":3}']]);
   items=[item];
   await page.goto(base+'/record/'+id);await page.getByText('合成發言').waitFor();await fits();
   // Whatever was ticked or typed is gone with the dialog, however it is closed: the voice is stored only when asked now.
   for(const [index,close] of [()=>page.getByRole('button',{name:'取消'}).click(),()=>page.getByRole('button',{name:'關閉'}).click(),()=>page.keyboard.press('Escape')].entries()){
    await page.getByRole('button',{name:'編輯說話者 1'}).click();
    await page.getByLabel('姓名',{exact:true}).fill('取消的姓名');await page.getByLabel(/^角色/).fill('取消的角色');await page.getByRole('checkbox').check();
    await close();await page.getByRole('dialog').waitFor({state:'hidden'});
    await page.getByRole('button',{name:'編輯說話者 1'}).click();
    assert.equal(await page.getByRole('checkbox').isChecked(),false);
    assert.equal(await page.getByLabel('姓名',{exact:true}).inputValue(),'說話者 1');
    assert.equal(await page.getByLabel(/^角色/).inputValue(),'老師');
    await page.getByLabel('姓名',{exact:true}).fill('只改姓名');
    await page.getByRole('button',{name:'儲存',exact:true}).click();
    await page.getByRole('dialog').waitFor({state:'hidden'});
    assert.deepEqual(calls.splice(0).map(call=>JSON.parse(call[2])),[{name:'只改姓名',enroll:false}],`closing ${index}`);
   }
   // Adding a voice to someone already in the library is asked on top of the speaker's own dialog.
   await page.getByRole('button',{name:'編輯說話者 1'}).click();
   await page.getByLabel('姓名',{exact:true}).fill('測試講師');
   await page.getByRole('checkbox').check();
   const library=await holdResponse(page,'**/api/voiceprints');
   await Promise.all([page.waitForRequest('**/api/voiceprints'),page.getByRole('button',{name:'儲存',exact:true}).click()]);
   const fields=[page.getByLabel('姓名',{exact:true}),page.getByLabel(/^角色/),page.getByRole('checkbox'),page.getByRole('button',{name:/填入建議姓名/})];
   const locked=await Promise.all(fields.map(field=>field.isDisabled()));
   library(people);
   await page.getByRole('dialog',{name:/聲紋庫已有「測試講師」/}).getByRole('button',{name:'取消'}).click();
   assert.equal(await page.getByLabel('姓名',{exact:true}).inputValue(),'測試講師');assert.deepEqual(calls,[]);
   await page.getByRole('button',{name:'儲存',exact:true}).click();
   await page.getByRole('button',{name:'是同一人，加入'}).click();
   await page.getByRole('dialog').first().waitFor({state:'hidden'});
   assert.equal(JSON.parse(calls.splice(0)[0][2]).addTo,'p1');
   // A stale copy of the original name must not be editable while confirmation is in flight.
   const confirm=await holdResponse(page,'**/speakers/s1');
   await Promise.all([page.waitForRequest('**/speakers/s1'),page.getByRole('button',{name:'確認並加入樣本'}).click()]);
   const pencilLocked=await page.getByRole('button',{name:'編輯說話者 1'}).isDisabled();
   confirm({...result,speakers:[{...result.speakers[0],name:'測試講師',suggestion:null,undoConfirmation:'sample'}]});
   const editConfirmed=page.getByRole('button',{name:'編輯測試講師'});
   await editConfirmed.waitFor();
   assert.deepEqual({pencilLocked,locked},{pencilLocked:true,locked:[true,true,true,true]});
   assert(await editConfirmed.isEnabled());
   // The library has its own sample metadata, even when the original recording is gone.
   people[0].samples=2;
   const samples=[{id:'old',source:null,addedAt:null},{id:'added',addedAt:meta.updatedAt,source:{recording:id,title:item.title,recordedAt:item.createdAt,speaker:'s1'}}];
   await page.route('**/voiceprints/p1/samples',route=>json(route,samples));
   await page.route('**/voiceprints/p1/samples/added',route=>{
    assert.equal(route.request().method(),'DELETE');
    samples.pop();people[0].samples=1;
    return route.fulfill({status:204});
   });
   await page.goto(base+'/voiceprints');await page.getByLabel('測試講師 的姓名').waitFor();await fits();
   await page.getByRole('button',{name:'查看 2 個樣本'}).click();
   const added=page.locator('ol li').filter({hasText:item.title});
   await added.getByText(/錄製時間/).waitFor();await added.getByText(/加入時間/).waitFor();await fits();
   await added.getByRole('button',{name:'移除樣本'}).click();
   await page.getByRole('dialog').getByRole('button',{name:'移除樣本'}).click();
   await added.waitFor({state:'detached'});
   await page.getByText(/舊版樣本 1/).waitFor();
   assert.equal(samples.length,1);
   await page.getByRole('button',{name:'刪除聲紋'}).first().click();
   await page.getByRole('dialog').getByRole('button',{name:'刪除聲紋'}).click();
   await page.getByText('已刪除「測試講師」的聲紋').waitFor();
   assert.deepEqual(calls.map(call=>call.slice(0,2)),[['DELETE','/api/voiceprints/p1']]);
   assert.deepEqual(errors,[]);
  } finally {await context.close();}
 }
 console.log('PASS recording pages: errors and retries, questions by keyboard, speaker enrollment, voiceprints, phone');
}
// The last keystrokes, a slow save, a full browser storage and a question whose answer never came.
async function lastKeystrokes(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 try {
  const page=await newPage();
  const state=await fixture(page);
  const editor=page.locator('.cm-content');
  await page.goto(base+reader);
  await edit(page,'第一段');
  await editor.press('End');await page.keyboard.type('，剛打完就重新載入');
  await page.reload();
  await page.getByText('已還原上次沒儲存的修改').waitFor();
  assert.equal(await editor.innerText(),'第一段，剛打完就重新載入');
  // Typed while the save was still on its way.
  state.store.delay=600;
  await editor.press('Control+s');
  await page.getByText('儲存中…').waitFor();
  await editor.press('End');await page.keyboard.type('，儲存中又打的');
  await page.getByText('有尚未儲存的修改').waitFor();
  assert.equal(state.store.note.markdown,'第一段，剛打完就重新載入');
  await page.reload();
  await page.getByText('已還原上次沒儲存的修改').waitFor();
  assert.equal(await editor.innerText(),'第一段，剛打完就重新載入，儲存中又打的');
  await editor.press('Control+s');await page.getByText(/已儲存/).waitFor(); // no false conflict
  assert.equal(state.store.note.markdown,'第一段，剛打完就重新載入，儲存中又打的');
  // The browser refuses to store the draft: say so while there is still time to save.
  await page.evaluate(()=>{const set=Storage.prototype.setItem;Storage.prototype.setItem=function(key,value){if(key.startsWith('marginalia:draft:'))throw new DOMException('full','QuotaExceededError');return set.call(this,key,value);};});
  await editor.press('End');await page.keyboard.type('！');
  await page.getByText(/瀏覽器無法備份草稿/).waitFor();
  await editor.press('Control+s');await page.getByText(/已儲存/).waitFor();
  await page.getByRole('button',{name:'完成',exact:true}).click();
  // Regenerating from a page that is out of date does not replace what was written since.
  state.store.note={...state.store.note,meta,version:'stale'};
  await page.reload();
  await page.getByRole('button',{name:'這頁筆記的更多動作'}).click();
  await page.getByRole('menuitem',{name:'重新產生這頁筆記'}).click();
  state.store.note={markdown:'別的分頁寫的',meta:{...meta,status:'edited'},review:null,version:'elsewhere'};
  await page.getByRole('dialog').getByRole('button',{name:'重新產生'}).click();
  await page.getByText(/所以沒有重新產生/).waitFor();
  assert.equal(state.started.length,0);
  await page.getByRole('dialog').getByRole('button',{name:'取消'}).click();
  await page.getByText('別的分頁寫的').waitFor();
  // The assistant could not be reached: the question outlives a reload and is asked again with its page.
  let down=true;const asked=[];
  await page.route('**/api/agents/chat',route=>{asked.push(JSON.parse(route.request().postData()));return down?route.abort():route.fallback();});
  await page.getByRole('button',{name:'AI 助教',exact:true}).click();
  await page.getByLabel('輸入問題').fill('斷線時問的問題');
  await page.getByRole('button',{name:'送出',exact:true}).click();
  await page.locator('aside[aria-label="AI 助教"]').getByText(/連不上 Marginalia/).waitFor();
  await page.goto(base+'/c/fixture/d/deck/2');
  await page.getByText('斷線時問的問題').waitFor();
  down=false;
  await page.locator('aside[aria-label="AI 助教"]').getByRole('button',{name:'再問一次'}).click();
  await page.getByText('合成串流回覆').waitFor();
  assert.equal(asked.at(-1).message,'斷線時問的問題');assert.equal(asked.at(-1).context.slide,1);
  assert.deepEqual(errors,[]);
  console.log('PASS last keystrokes, a slow save, a full storage, a stale regenerate and an unanswered question');
 } finally {await context.close();}
}
// Looking at the setup of an exam saves nothing; what is hidden from the list stays in the scope until taken out.
async function examScope(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 try {
  const page=await newPage();await fixture(page);
  const puts=[];let exam={id:'midterm',title:'期中考',scope:{decks:['deck','deck-hidden','deck-gone'],videos:['gone-video']},options:{minutes:30}};
  await page.route('**/api/courses/fixture',route=>json(route,{...course,info:{...info,hiddenDecks:['deck-hidden']},decks:[...course.decks,{id:'deck-hidden',title:'收起來的簡報',slideCount:3},{id:'deck-new',title:'還沒轉換的簡報'}]}));
  await page.route('**/exams/midterm',route=>{
   if(route.request().method()==='PUT'){const body=JSON.parse(route.request().postData());puts.push(body);exam={...exam,...body};return json(route,exam).catch(()=>{});}
   return json(route,{exam,uploads:[],handout:[],quiz:null});
  });
  await page.route('**/exams/midterm/handout',route=>json(route,[]));
  await page.goto(base+'/c/fixture/exam/midterm/setup');
  await page.getByText('收起來的簡報').waitFor();
  await page.getByText('已刪除的投影片（deck-gone）').waitFor();
  await page.getByText('尚未轉換').waitFor();
  await page.waitForTimeout(1200);
  await page.getByRole('link',{name:'講義',exact:true}).click();
  await page.getByRole('link',{name:'準備',exact:true}).click();
  assert.deepEqual(puts,[]);
  await page.getByLabel(/還沒轉換的簡報/).check();
  await page.reload(); // at once: the change is sent while the page goes away
  await page.getByLabel(/還沒轉換的簡報/).waitFor();
  assert(await page.getByLabel(/還沒轉換的簡報/).isChecked());
  assert.deepEqual([...puts.at(-1).scope.decks].sort(),['deck','deck-gone','deck-hidden','deck-new']);
  assert.deepEqual(puts.at(-1).scope.videos,['gone-video']);
  assert.equal('options' in puts.at(-1),false);
  await page.getByRole('button',{name:'移除 收起來的簡報'}).click();
  await page.getByText('設定已儲存').waitFor();
  await page.waitForTimeout(900);
  assert(!puts.at(-1).scope.decks.includes('deck-hidden'));
  assert.deepEqual(errors,[]);
  console.log('PASS exam setup: opening it saves nothing, unlisted slides are kept and can be removed, a quick reload loses nothing');
 } finally {await context.close();}
}
// Import, export and generating: every failure says which step to repeat, and exporting says what becomes public.
async function courseSteps(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 try {
  const page=await newPage();const state=await fixture(page);
  let uploads=0,scans=0,down=false,result={saved:['materials/a.pdf'],rejected:[],unchanged:[]};
  await page.route('**/upload',route=>{uploads++;down=!result.scanFailed;return json(route,result);});
  await page.route('**/scan',route=>{scans++;return json(route,{decks:[],videos:[]});});
  await page.route('**/api/courses/fixture',route=>down?route.abort():json(route,{...course,decks:[{...course.decks[0],rendered:true}]}));
  await page.goto(base+'/c/fixture');
  const pick=()=>page.locator('input[type=file]').setInputFiles({name:'a.pdf',mimeType:'application/pdf',buffer:Buffer.from('%PDF a')});
  await pick();
  await page.getByText(/檔案已經匯入，但畫面沒有更新/).waitFor();
  down=false;
  await page.getByRole('alert').getByRole('button',{name:'再試一次'}).click();
  await page.getByText(/檔案已經匯入，但畫面沒有更新/).waitFor({state:'detached'});
  assert.equal(uploads,1);
  result={saved:['materials/a.pdf'],rejected:[],unchanged:[],scanFailed:true};
  await pick();
  await page.getByText(/檔案已經存好，但整理時出了問題/).waitFor();
  await page.getByRole('alert').getByRole('button',{name:'再試一次'}).click();
  await page.getByText(/檔案已經存好，但整理時出了問題/).waitFor({state:'detached'});
  assert.equal(uploads,2);assert.equal(scans,1);
  // Export: what becomes public is listed and can be left out.
  await page.getByRole('button',{name:'課程的更多動作'}).click();
  await page.getByRole('menuitem',{name:'匯出網站'}).click();
  const dialog=page.getByRole('dialog',{name:'匯出網站'});
  await dialog.getByText('還沒轉換的簡報').waitFor();
  await dialog.getByText(/「期末考」有些講義或題目用到沒公開的投影片/).waitFor();
  await dialog.getByLabel(/逐字稿/).uncheck();
  // Notes and handout sections the user edited are two questions, and the counts follow the answers.
  await dialog.getByLabel('你自己編輯過的筆記（1 頁）').waitFor();
  await dialog.getByLabel('你自己編輯過的講義（1 節）').uncheck();
  await dialog.getByLabel('考前複習「期中考」（1 節講義、3 題和解答）').uncheck();
  await dialog.getByLabel(/你自己編輯過的講義/).waitFor({state:'detached'});
  // The course changed after the list was shown: nothing starts until the new list was seen.
  let refusals=0;
  await page.route('**/fixture/jobs',route=>{
   const body=JSON.parse(route.request().postData());
   if(body.kind!=='export'||body.options.version===state.store.export.version)return route.fallback();
   refusals++;return route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'課程內容在確認之後有變動'})});
  });
  state.store.export={...exportInfo,version:'list-2',contents:{...exportInfo.contents,notes:3}};
  await dialog.getByRole('button',{name:'開始匯出'}).click();
  await dialog.getByText(/課程內容剛剛有變動/).waitFor();
  await dialog.getByText(/3 頁筆記/).waitFor();
  assert.equal(refusals,1);assert.equal(state.started.length,0);
  assert.equal(await dialog.getByLabel(/逐字稿/).isChecked(),false);
  await dialog.getByRole('button',{name:'開始匯出'}).click();
  await dialog.waitFor({state:'hidden'});
  assert.deepEqual(state.started.at(-1).options,{version:'list-2',videoUrls:info.videoUrls,base:'/',exclude:{transcripts:true,speakerNotes:false,edited:false,editedSections:true,exams:['midterm']}});
  // A finished export can still be downloaded after a reload, until the course no longer matches it.
  Object.assign(state.job,{kind:'export',state:'done',progress:1});
  state.store.export={...exportInfo,latest:{job:'job-9',createdAt:meta.updatedAt,base:'/',size:10}};
  await page.route('**/export/job-9',route=>route.fulfill({contentType:'application/zip',headers:{'Content-Disposition':'attachment; filename=site.zip'},body:'PK'}));
  await page.reload();
  const openExport=async()=>{await page.getByRole('button',{name:'課程的更多動作'}).click();await page.getByRole('menuitem',{name:'匯出網站'}).click();await dialog.getByText(/上次匯出/).waitFor();};
  await openExport();
  const [download]=await Promise.all([page.waitForEvent('download'),dialog.getByRole('button',{name:'下載網站（ZIP）'}).click()]);
  assert(download.url().endsWith('/export/job-9'));
  state.store.export=exportInfo;
  await dialog.getByRole('button',{name:'下載網站（ZIP）'}).click();
  await page.getByText('這份網站已經過期').waitFor();
  await page.keyboard.press('Escape');
  // An account that could not be checked is neither ready nor logged out.
  let accountsDown=true;const before=state.started.length;
  await page.route('**/api/agents/accounts',route=>accountsDown?route.abort():json(route,[account]));
  await page.getByRole('button',{name:'產生筆記'}).click();
  const generate=page.getByRole('dialog',{name:'產生筆記'});
  await generate.getByText(/還無法確認 Claude 帳號/).waitFor();
  assert(await generate.getByRole('button',{name:'開始產生'}).isDisabled());
  accountsDown=false;
  await generate.getByRole('button',{name:'重新檢查'}).click();
  await generate.getByRole('button',{name:'開始產生'}).dblclick();
  await generate.waitFor({state:'hidden'});
  assert.equal(state.started.length,before+1);
  assert.deepEqual(errors,[]);
  console.log('PASS import retries only the failed step; export lists and leaves out content, downloads and expires; account checks');
 } finally {await context.close();}
}
// A handout section saved elsewhere, a deck that could not be converted, and a phone turned on its side.
async function handoutAndConversion(browser, base) {
 const {context,errors,page:newPage}=await openPage(browser);
 try {
  const page=await newPage();const state=await fixture(page);
  let section={section:1,title:'行程',status:'generated',markdown:'原本的講義',version:'s1'};
  await page.route('**/exams/midterm',route=>json(route,{exam:{id:'midterm',title:'期中考',scope:{decks:['deck'],videos:[]}},uploads:[],handout:[section],quiz:null}));
  await page.route('**/exams/midterm/handout',route=>json(route,[section]));
  await page.route('**/exams/midterm/handout/1',route=>{
   const body=JSON.parse(route.request().postData());
   if(body.version!==section.version)return route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'這份內容在別的地方改過了',current:{markdown:section.markdown,meta:section,version:section.version}})});
   section={...section,status:'edited',markdown:body.markdown,version:`s${Number(section.version.slice(1))+1}`};
   const {markdown:_,version,...sectionMeta}=section;return json(route,{meta:sectionMeta,version});
  });
  await page.goto(base+'/c/fixture/exam/midterm/handout');
  await edit(page,'我改的講義');
  section={...section,markdown:'別人先存的講義',version:'s5'};
  const save=()=>page.getByRole('button',{name:'完成',exact:true}).click();
  const dialog=page.getByRole('dialog',{name:'這份內容在別的地方改過了'});
  await save();await dialog.getByText('別人先存的講義').waitFor();
  await page.keyboard.press('Escape');
  await page.reload();
  await page.waitForFunction(()=>document.querySelector('.cm-content')?.innerText==='我改的講義');
  await save();await dialog.getByRole('button',{name:'用已儲存的'}).click();
  await page.locator('.prose-note').getByText('別人先存的講義').waitFor();
  await page.getByRole('button',{name:'換回我的'}).click();
  await page.waitForFunction(()=>document.querySelector('.cm-content')?.innerText==='我改的講義');
  section={...section,markdown:'又被改了一次',version:'s9'};
  await save();await dialog.getByRole('button',{name:'用我的'}).click();
  await page.waitForFunction(()=>!document.querySelector('[role=dialog]'));
  await save();await page.locator('.prose-note').getByText('我改的講義').waitFor();
  assert.equal(section.markdown,'我改的講義');
  // The handout is generated again and gets shorter while its last section is being edited, seen by saving or by a reload.
  for(const [reload,left] of [[false,2],[true,2],[false,3],[true,3]]){
   let list=[1,2,3,4].map(n=>({section:n,title:`第${n}節`,status:'generated',markdown:`內容${n}`,version:`n${n}`}));
   const refused=[];
   await page.unroute('**/exams/midterm/handout');await page.unroute('**/exams/midterm/handout/1');
   await page.route('**/exams/midterm/handout',route=>json(route,list));
   await page.route('**/exams/midterm/handout/*',route=>{
    const n=Number(route.request().url().split('/').at(-1)),body=JSON.parse(route.request().postData());
    if(n===list.length+1&&body.version!==null){refused.push(n);return route.fulfill({status:409,contentType:'application/json',body:JSON.stringify({detail:'這份內容在別的地方改過了',current:null})});}
    if(n>list.length+1){refused.push(n);return route.fulfill({status:404,contentType:'application/json',body:JSON.stringify({detail:'找不到講義段落'})});}
    assert.equal(body.version,null);
    const saved={section:n,title:'第四節',status:'edited',markdown:body.markdown,version:'new'};
    list=[...list.filter(s=>s.section!==n),saved];
    const {markdown:_,version,...sectionMeta}=saved;return json(route,{meta:sectionMeta,version});
   });
   await page.goto(base+'/c/fixture/exam/midterm/handout');
   await page.locator('#section-4').getByRole('button',{name:'編輯'}).click();
   await page.locator('.cm-content').fill('第四節我改過的');
   list=list.slice(0,left);
   if(reload)await page.reload();else await save();
   await page.getByText('講義變短了，你沒儲存的這節接在最後').waitFor();
   assert.equal(refused.length,reload?0:1);
   await page.waitForTimeout(300);assert.equal(await page.locator('[data-sonner-toast]').count(),1);assert.equal(await page.getByRole('dialog').count(),0);
   assert.equal(await page.locator('.cm-content').innerText(),'第四節我改過的');
   await save();await page.locator(`#section-${left+1} .prose-note`).getByText('第四節我改過的').waitFor();
   assert.equal(await page.evaluate(()=>Object.keys(localStorage).filter(key=>key.startsWith('marginalia:draft:')).length),0);
  }
  // A late refresh for section 4 must not move the draft that replaced it.
  const original=[1,2,3,4].map(n=>({...section,section:n,title:`第${n}節`,markdown:`內容${n}`}));
  const handout='**/exams/midterm/handout';
  await page.route(handout,route=>json(route,original));
  await page.goto(base+'/c/fixture/exam/midterm/handout');
  await page.locator('#section-4').getByRole('button',{name:'編輯'}).click();
  await page.locator('.cm-content').fill('放棄的第四節');
  await page.route(handout+'/4',route=>route.fulfill({status:404,json:{detail:'找不到講義段落'}}));
  const refresh=await holdResponse(page,handout);
  await Promise.all([page.waitForRequest(handout),save()]);
  await page.locator('#section-1').getByRole('button',{name:'編輯'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'放棄修改'}).click();
  await page.locator('#section-1 .cm-content').fill('只改第一節');
  await page.route(handout+'/*',route=>json(route,{meta:original[0],version:'saved'}));
  refresh(original.slice(0,2));
  const [write]=await Promise.all([page.waitForRequest(handout+'/*'),save()]);
  assert.equal(new URL(write.url()).pathname.split('/').at(-1),'1');
  assert.deepEqual(write.postDataJSON(),{markdown:'只改第一節',version:section.version});
  await page.locator('#section-1 .prose-note').getByText('只改第一節').waitFor();
  // Converting failed before this page was opened: the reason is here, not only on the course page.
  await page.route('**/api/courses/fixture/decks/deck',route=>json(route,{deck:course.decks[0],slides:[]}));
  await page.route('**/api/jobs?*',route=>json(route,state.started.length?[state.job]:[{...state.job,kind:'render',state:'failed',error:'這份 PDF 打不開，檔案可能壞了',params:{decks:['deck']}}]));
  await page.goto(base+reader);
  await page.getByText('這份 PDF 打不開，檔案可能壞了').waitFor();
  await page.getByRole('button',{name:'再試一次'}).click();
  await page.getByText('等待進度').waitFor();
  assert.deepEqual(errors,[]);
 } finally {await context.close();}
 const phone=await openPage(browser,{viewport:{width:375,height:667},hasTouch:true,isMobile:true});
 try {
  const page=await phone.page();await fixture(page);
  // Chromium here has no codec for real recordings; a generated WAV plays the same way.
  const seconds=60,rate=8000,wav=Buffer.alloc(44+seconds*rate,128);
  wav.write('RIFF',0);wav.writeUInt32LE(36+seconds*rate,4);wav.write('WAVEfmt ',8);wav.writeUInt32LE(16,16);wav.writeUInt16LE(1,20);wav.writeUInt16LE(1,22);wav.writeUInt32LE(rate,24);wav.writeUInt32LE(rate,28);wav.writeUInt16LE(1,32);wav.writeUInt16LE(8,34);wav.write('data',36);wav.writeUInt32LE(seconds*rate,40);
  await page.route('**/files/fixture/materials/test.mp4',route=>{
   const from=Number(/bytes=(\d+)/.exec(route.request().headers().range??'')?.[1]??0);
   return route.fulfill({status:206,contentType:'audio/wav',headers:{'Accept-Ranges':'bytes','Content-Range':`bytes ${from}-${wav.length-1}/${wav.length}`},body:wav.subarray(from)});
  });
  await page.goto(base+reader);
  await page.locator(NOTES+' button.timestamp').first().click();
  const at=()=>page.locator('video').evaluate(v=>[v.readyState,v.paused,v.currentTime]);
  await page.waitForFunction(()=>document.querySelector('video')?.currentTime>=12);
  await page.locator('video').evaluate(v=>{v.pause();v.currentTime=40;});
  await page.waitForFunction(()=>!document.querySelector('video').seeking);await page.waitForTimeout(200);
  await page.setViewportSize({width:667,height:375});
  await page.waitForFunction(()=>document.querySelector('video')?.currentTime>=39);
  assert.equal((await at())[1],true);
  assert.deepEqual(phone.errors,[]);
 } finally {await phone.context.close();}
 console.log('PASS handout conflicts, a shorter handout, a failed conversion explained in the reader, playback kept when a phone is turned');
}
// Portrait phones: room to write, and a recording that shows up and keeps its place.
async function phones(browser, base) {
 for(const [width,height] of [[320,568],[375,667]]) {
  const {context,errors,page:newPage}=await openPage(browser,{viewport:{width,height},hasTouch:true,isMobile:true});
  try {
   const page=await newPage();await fixture(page);
   await page.route('**/api/courses/fixture/decks/deck',route=>json(route,{deck:{...course.decks[0],width:1024,height:768},slides}));
   await page.route('**/api/agents/chat',route=>route.fulfill({contentType:'text/event-stream',body:'data: {"type":"start","chatId":"c"}\n\ndata: {"type":"text","delta":"老師在 [00:14](video:video-b?t=14) 講的"}\n\ndata: {"type":"done","chatId":"c"}\n\n'}));
   await page.goto(base+reader);
   await page.getByRole('button',{name:'編輯',exact:true}).click();
   const editor=page.locator('.cm-editor');await editor.waitFor();
   const room=async()=>(await editor.boundingBox()).height;
   assert(await room()>=height*.4,`${width}x${height}: ${await room()}`);
   assert((await page.getByRole('toolbar').boundingBox()).height<60);
   await page.getByRole('button',{name:'看投影片'}).click();
   await page.locator('section[aria-label="投影片"] img').first().waitFor();
   assert(await room()>=height*.18,`with the slide, ${width}x${height}: ${await room()}`);
   if(process.env.WEB_SCREENSHOTS)await page.screenshot({path:`${process.env.WEB_SCREENSHOTS}/edit-${width}.png`});
   await page.getByRole('button',{name:'完成',exact:true}).click();
   await page.getByRole('tab',{name:'AI 助教',exact:true}).click();
   await page.getByLabel('輸入問題').fill('在哪裡講的');
   await page.getByRole('button',{name:'送出',exact:true}).click();
   await page.locator('.prose-chat button.timestamp').click();
   const video=page.locator('video');await video.waitFor(); // visible, not only in the page
   await video.evaluate(element=>{element.same=true;});
   await page.getByRole('tab',{name:'AI 助教',exact:true}).click();
   await video.waitFor({state:'hidden'});
   await page.getByRole('tab',{name:'閱讀',exact:true}).click();
   await video.waitFor();
   assert.equal(await video.evaluate(element=>element.same),true);
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),width);
   assert.deepEqual(errors,[]);
  } finally {await context.close();}
 }
 const {context,page:newPage}=await openPage(browser,{reducedMotion:'reduce'});
 try {
  const page=await newPage();await fixture(page);
  await page.goto(base+'/');
  await page.locator('.rise-in').first().waitFor();
  assert.deepEqual(await page.evaluate(()=>['rise-in','appear-late','line-loader-bar'].map(name=>{const probe=document.createElement('div');probe.className=name;document.body.append(probe);return getComputedStyle(probe).animationName;})),['none','none','none']);
 } finally {await context.close();}
 console.log('PASS phones: room to write at 320 and 375, the recording appears and keeps its place; reduced motion');
}
// A few at a time: with all of them at once a small machine starts dropping requests for Vite's modules.
const SIDE_BY_SIDE=process.env.WEB_SCENARIOS?Number(process.env.WEB_SCENARIOS):Math.max(2,Math.min(6,Math.floor(require('node:os').availableParallelism()/2)));
assert(Number.isInteger(SIDE_BY_SIDE)&&SIDE_BY_SIDE>0,'WEB_SCENARIOS must be a positive whole number');
// The browser as one scenario sees it. Its contexts stay open until the scenario is reported, so a failure comes with
// what the pages showed, their errors, and the local requests that never got an answer (the page may not have loaded).
function watch(browser) {
 const contexts=[],pages=[];
 const open=async options=>{
  const context=await browser.newContext(options);
  contexts.push(context.close.bind(context));
  context.close=async()=>{};
  context.on('page',page=>{
   const seen={page,log:[],last:null};pages.push(seen);
   page.on('pageerror',error=>seen.log.push(`page error: ${error.message}`));
   page.on('crash',()=>seen.log.push('page crashed'));
   page.on('requestfailed',request=>{
    const {origin,pathname}=new URL(request.url());
    // Cancelled by the page itself, by leaving it or aborting an upload.
    if([local,preview].some(site=>new URL(site).origin===origin)&&request.failure()?.errorText!=='net::ERR_ABORTED')seen.log.push(`request failed: ${pathname} ${request.failure()?.errorText}`);
   });
  });
  return context;
 };
 const single=async options=>{
  const page=await (await open(options)).newPage();
  page.close=async()=>{};
  return page;
 };
 return {
  browser:{newContext:open,newPage:single},
  report:async name=>(await Promise.all(pages.map(async({page,log},index)=>{
   const lines=[`page ${index+1}: ${page.url()}${page.isClosed()?' (closed)':''}`,...log.slice(0,12)];
   if(log.length>12)lines.push(`and ${log.length-12} more`);
   if(!page.isClosed()) {
    const text=await page.locator('body').innerText({timeout:2000}).catch(error=>`unreadable: ${error.message}`);
    lines.push(`shows: ${text.replace(/\s+/g,' ').slice(0,600)||'(nothing)'}`);
    if(process.env.WEB_SHOTS) {
     const file=`${process.env.WEB_SHOTS}/${name}-${index+1}.png`;
     await page.screenshot({path:file,timeout:5000}).then(()=>lines.push(`screenshot: ${file}`),()=>{});
    }
   }
   return lines.join('\n  ');
  }))).join('\n'),
  close:()=>Promise.all(contexts.map(close=>close().catch(()=>{}))),
 };
}
// Every failure is reported.
(async()=>{
 const browser=await chromium.launch({headless:true,executablePath:process.env.WEB_BROWSER_PATH||process.env.CHROME_PATH||'/usr/bin/google-chrome',args:['--no-sandbox']});
 const scenarios=process.env.WEB_STATIC_ONLY?[exportedStatic]:[readerAndCourse,exportedStatic,mermaidStaysLocal,uploadBeforeLeave,landscapeOverlays,uploadCancelledByLayout,unicodeVideoLinks,examFlow,examStaleQuiz,nothingLost,twoTabs,draftRules,imageInserts,exportWithoutVideo,recordingPages,lastKeystrokes,examScope,courseSteps,handoutAndConversion,phones];
 try {
  const waiting=[...scenarios];
  await Promise.all(Array.from({length:SIDE_BY_SIDE},async()=>{
   for(let scenario;(scenario=waiting.shift());){
    const watched=watch(browser);
    try {await scenario(watched.browser,local);}
    catch(error) {console.error(`FAIL ${scenario.name}`,error,await watched.report(scenario.name));process.exitCode=1;}
    finally {await watched.close();}
   }
  }));
 } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
