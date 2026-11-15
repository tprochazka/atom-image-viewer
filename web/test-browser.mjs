import fs from 'node:fs/promises';
import path from 'node:path';

const endpoint = 'http://127.0.0.1:8782';
const site = 'http://127.0.0.1:8781/';
const output = path.resolve('.local/product-web-qa');
await fs.mkdir(output, { recursive: true });
const version = await (await fetch(`${endpoint}/json/version`)).json();
const ws = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let sequence = 0;
const pending = new Map();
ws.onmessage = ({data}) => {
  const message = JSON.parse(data);
  if (!message.id || !pending.has(message.id)) return;
  const {resolve, reject} = pending.get(message.id);
  pending.delete(message.id);
  message.error ? reject(new Error(JSON.stringify(message.error))) : resolve(message.result);
};
function send(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    pending.set(id, {resolve, reject});
    ws.send(JSON.stringify({id, method, params, ...(sessionId ? {sessionId} : {})}));
  });
}
const {targetId} = await send('Target.createTarget', {url: 'about:blank'});
const {sessionId} = await send('Target.attachToTarget', {targetId, flatten: true});
const call = (method, params) => send(method, params, sessionId);
async function evaluate(expression) {
  const result = await call('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true});
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.text + ': ' + JSON.stringify(result.exceptionDetails.exception));
  return result.result.value;
}
const results = [];
function check(name, pass, details) { results.push({name, pass: !!pass, ...(details === undefined ? {} : {details})}); }
async function viewport(width, height) {
  await call('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor: 1, mobile: false});
  await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
}
async function screenshot(name) {
  const image = await call('Page.captureScreenshot', {format:'png', captureBeyondViewport: false});
  await fs.writeFile(path.join(output, name), Buffer.from(image.data, 'base64'));
}
try {
  await call('Page.enable');
  await call('Runtime.enable');
  await viewport(1440, 900);
  await call('Page.navigate', {url: site});
  await evaluate("new Promise(resolve => document.readyState === 'complete' ? resolve() : addEventListener('load', resolve, {once:true}))");
  await evaluate("localStorage.clear()");
  await call("Page.reload");
  await new Promise(resolve => setTimeout(resolve, 700));
  let state = await evaluate(`({lang:document.documentElement.lang,title:document.title,description:document.querySelector('meta[name=description]').content,shots:window.ATOM_SCREENSHOTS?.length,photos:window.ATOM_DEMO_PHOTOS?.length,release:window.ATOM_RELEASE,hero:document.querySelector('#heroPhoto img').getAttribute('src')})`);
  check('Czech default and metadata', state.lang === 'cs' && state.title.includes('prohlížeč') && state.description.toLowerCase().includes('prohlížeč'), state);
  check('Manifests and screenshot hero', state.shots === 9 && state.photos >= 7 && state.hero.includes('screenshots/'), state);
  await screenshot('desktop-cs.png');
  await evaluate("document.querySelectorAll('.details-choice')[2].dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'})); scrollTo({top:document.querySelector('.details-section').offsetTop,behavior:'instant'}); new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))");
  await screenshot('desktop-cs-features.png');
  await evaluate("document.querySelectorAll('.details-choice')[0].dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'})); scrollTo({top:0,behavior:'instant'})");
  await evaluate("document.querySelector('#language').click()");
  state = await evaluate(`({lang:document.documentElement.lang,title:document.title,description:document.querySelector('meta[name=description]').content,aria:document.querySelector('#closeLightbox').getAttribute('aria-label'),labels:[...document.querySelectorAll('#galleryFilters button')].map(b=>b.textContent)})`);
  check('English metadata, aria and category labels', state.lang === 'en' && state.title.includes('photo viewer') && state.description.includes('Windows') && state.aria === 'Close' && state.labels.includes('Organize') && state.labels.includes('Slideshow') && state.labels.includes('Customize'), state);
  await call("Page.reload");
  await new Promise(resolve=>setTimeout(resolve,700));
  check('Language persists after reload', await evaluate("document.documentElement.lang === 'en'"));
  state = await evaluate(`(()=>{const b=document.querySelector('#theme'); const before=localStorage.getItem('atom-web-theme'); b.click(); const first=localStorage.getItem('atom-web-theme'); b.click(); const second=localStorage.getItem('atom-web-theme'); b.click(); const third=localStorage.getItem('atom-web-theme');return {before,first,second,third}})()`);
  check('Theme cycles system, light, dark', state.first === 'light' && state.second === 'dark' && state.third === 'system', state);
  await evaluate("document.querySelector('#theme').click();document.querySelector('#theme').click()");
  await call("Page.reload");
  await new Promise(resolve=>setTimeout(resolve,700));
  check('Dark theme persists after reload', await evaluate("localStorage.getItem('atom-web-theme') === 'dark' && document.body.classList.contains('dark')"));
  await screenshot('desktop-en-dark.png');
  state = await evaluate(`(()=>{let f=[...document.querySelectorAll('#featureFilters button')].find(x=>x.textContent==='Edit');f.click();let features=document.querySelectorAll('.feature-item').length;let b=[...document.querySelectorAll('#galleryFilters button')].find(x=>x.textContent==='Slideshow');b.click();return {features,gallery:document.querySelectorAll('.gallery-card').length,expected:ATOM_SCREENSHOTS.filter(x=>x.category==='slideshow').length}})()`);
  check('Feature and gallery filters', state.features === 2 && state.gallery === state.expected && state.gallery > 0, state);
  state = await evaluate(`(()=>{let b=[...document.querySelectorAll('.details-choice')];let initial=document.querySelector('.details-preview-image img').getAttribute('src');b[2].dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'}));let hovered=document.querySelector('.details-preview-image img').getAttribute('src');let text=document.querySelector('.details-preview p').textContent;b[3].focus();return {initial,hovered,text,focused:document.querySelector('.details-preview-image img').getAttribute('src'),selected:b[3].getAttribute('aria-pressed')}})()`);
  check('Feature preview updates on hover and keyboard focus', state.initial.includes('folder-grid') && state.hovered.includes('slideshow-mix') && state.text.includes('SQLite') && state.focused.includes('crop') && state.selected === 'true', state);
  state = await evaluate(`(()=>{document.querySelector('.details-preview-image').click();let src=document.querySelector('#lightboxImage').getAttribute('src');document.querySelector('#closeLightbox').click();return src})()`);
  check('Feature preview opens matching screenshot', state.includes('crop'), state);
  state = await evaluate(`(()=>{document.querySelector('#heroPhoto').focus();document.querySelector('#heroPhoto').click();let d=document.querySelector('#lightbox'),first=document.querySelector('#lightboxImage').src;document.querySelector('#nextImage').click();let second=document.querySelector('#lightboxImage').src;document.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowLeft',bubbles:true}));let back=document.querySelector('#lightboxImage').src;return {open:d.open,first,second,back}})()`);
  check('Hero opens lightbox; next and keyboard previous', state.open && state.first !== state.second && state.first === state.back, state);
  state = await evaluate(`(()=>{let d=document.querySelector('#lightbox'),first=document.querySelector('#lightboxImage').src;document.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true}));let next=document.querySelector('#lightboxImage').src;const point=(x)=>new Touch({identifier:1,target:d,clientX:x,clientY:100});d.dispatchEvent(new TouchEvent('touchstart',{changedTouches:[point(300)],bubbles:true}));d.dispatchEvent(new TouchEvent('touchend',{changedTouches:[point(100)],bubbles:true}));return {first,next,swipe:document.querySelector('#lightboxImage').src}})()`);
  check('Arrow right and swipe advance images', state.first !== state.next && state.next !== state.swipe, state);
  await call('Input.dispatchKeyEvent', {type:'keyDown', key:'Escape', code:'Escape', windowsVirtualKeyCode:27});
  await call('Input.dispatchKeyEvent', {type:'keyUp', key:'Escape', code:'Escape', windowsVirtualKeyCode:27});
  state = await evaluate(`({closed:!document.querySelector('#lightbox').open,focus:document.activeElement.id})`);
  check('Escape closes lightbox and restores focus', state.closed && state.focus === 'heroPhoto', state);
  state = await evaluate(`(()=>{let b=document.querySelector('.gallery-card');b.focus();b.click();let open=document.querySelector('#lightbox').open;document.querySelector('#closeLightbox').click();return {open,closed:!document.querySelector('#lightbox').open,focus:document.activeElement===b}})()`);
  check('Gallery lightbox closes and restores focus', state.open && state.closed && state.focus, state);
  state = await evaluate(`({count:document.querySelectorAll('#photoStrip figure').length,sources:[...document.querySelectorAll('#photoStrip figcaption')].filter(x=>x.querySelector('a[href^="https://"]')).length,licenses:ATOM_DEMO_PHOTOS.filter(x=>x.licenseUrl).length})`);
  check('Photo credits and licence links', state.count >= 7 && state.sources === state.count && state.licenses === state.count, state);
  state = await evaluate(`(async()=>{let paths=[...new Set([...ATOM_SCREENSHOTS.flatMap(x=>[x.src,x.thumbnail]),...ATOM_DEMO_PHOTOS.map(x=>x.src),'assets/brand/app-master.png','assets/brand/app-64.png'])].filter(Boolean);let checked=await Promise.all(paths.map(async p=>({path:p,status:(await fetch(p)).status})));return {count:checked.length,failed:checked.filter(x=>x.status!==200)}})()`);
  check('Image assets return HTTP 200', state.failed.length === 0, state);
  state = await evaluate(`(()=>{let r=window.ATOM_RELEASE,b=document.querySelector('#downloadLink');return {available:r?.available,href:b.getAttribute('href'),disabled:b.getAttribute('aria-disabled'),info:document.querySelector('#releaseInfo').textContent}})()`);
  check('Download reflects release manifest', state.available ? !!state.href && state.disabled !== 'true' : !state.href && state.disabled === 'true', state);
  for (const width of [390, 320]) {
    await viewport(width, 844);
    state = await evaluate(`({width:innerWidth,scroll:document.documentElement.scrollWidth,nav:getComputedStyle(document.querySelector('nav')).display,links:[...document.querySelectorAll('nav a')].filter(x=>x.getBoundingClientRect().width>0).length})`);
    check(`Mobile ${width}px: no horizontal overflow, navigation visible`, state.scroll <= state.width && state.nav !== 'none' && state.links === 3, state);
    await evaluate("scrollTo({top:0,behavior:'instant'}); new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))");
    await screenshot(`mobile-${width}.png`);
    state = await evaluate(`(()=>{let b=document.querySelectorAll('.details-choice')[4];b.click();let img=document.querySelector('.details-preview-image img');scrollTo({top:document.querySelector('.details-section').offsetTop,behavior:'instant'});return {src:img.getAttribute('src'),selected:b.getAttribute('aria-pressed'),scroll:document.documentElement.scrollWidth,width:innerWidth}})()`);
    check(`Mobile ${width}px: feature preview tap`, state.src.includes('favorites-grid') && state.selected === 'true' && state.scroll <= state.width, state);
    await screenshot(`mobile-features-${width}.png`);
  }
} catch (error) { check('Unexpected browser error', false, String(error)); }
finally {
  await fs.writeFile(path.join(output, 'results.json'), JSON.stringify({timestamp:new Date().toISOString(),site,results}, null, 2));
  console.log(JSON.stringify({passed:results.filter(x=>x.pass).length,total:results.length,failed:results.filter(x=>!x.pass),output}, null, 2));
  await send('Target.closeTarget', {targetId});
  if (process.argv.includes('--close')) await send('Browser.close');
  ws.close();
}
if (results.some(x=>!x.pass)) process.exitCode = 1;
