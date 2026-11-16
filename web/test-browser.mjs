import fs from 'node:fs/promises';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const endpoint = 'http://127.0.0.1:8782';
const site = 'http://127.0.0.1:8781/';
const fileSite = pathToFileURL(path.resolve('web/index.html')).href;
const output = path.resolve('.local/product-web-qa');
await fs.mkdir(output, { recursive: true });
const version = await (await fetch(`${endpoint}/json/version`)).json();
const ws = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let sequence = 0;
const pending = new Map();
const mediaRequests = [];
ws.onmessage = ({data}) => {
  const message = JSON.parse(data);
  if (message.method === 'Network.requestWillBeSent' && /\.mp4(?:$|[?#])/i.test(message.params.request.url)) {
    mediaRequests.push(message.params.request.url);
  }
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
  await call('Network.enable');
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
  await evaluate(`(()=>{if(document.documentElement.lang!=='cs')document.querySelector('#language').click()})()`);
  await evaluate("new Promise(r=>setTimeout(r,400))");
  await evaluate("(async()=>{document.documentElement.style.scrollBehavior='auto';const section=document.querySelector('.video-section');scrollTo(0,scrollY+section.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
  state = await evaluate(`(()=>{const cards=[...document.querySelectorAll('#videoGrid .video-card')],items=window.ATOM_VIDEOS||[];return {count:cards.length,manifest:items.length,labels:cards.map((card,i)=>({title:card.querySelector('h3').textContent,aria:card.querySelector('video').getAttribute('aria-label'),play:card.querySelector('.video-play').getAttribute('aria-label'),expected:items[i]?.title?.cs,src:card.querySelector('video').getAttribute('src'),poster:card.querySelector('video').getAttribute('poster'),preload:card.querySelector('video').preload,controls:card.querySelector('video').controls,autoplay:card.querySelector('video').autoplay}))}})()`);
  state.prePlayMp4Requests = mediaRequests.slice();
  check('Three Czech video cards without eager media requests or idle controls', state.count === 3 && state.manifest === 3 && state.labels.every(x => x.title === x.expected && x.aria === x.expected && x.play?.startsWith('Přehrát video:') && !x.src && x.poster && x.preload === 'none' && !x.controls && !x.autoplay) && state.prePlayMp4Requests.length === 0, {state});
  await screenshot('desktop-cs-videos.png');
  state = await evaluate(`(async()=>{const cards=[...document.querySelectorAll('#videoGrid .video-card')];const first=cards[0].querySelector('video');window.__qaFirstVideo=first;const playing=new Promise(resolve=>{const timer=setTimeout(()=>resolve(false),20000);first.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});cards[0].querySelector('.video-play').click();const started=await playing;await new Promise(r=>setTimeout(r,700));return {started,src:first.getAttribute('src'),paused:first.paused,readyState:first.readyState,width:first.videoWidth,height:first.videoHeight,currentTime:first.currentTime,duration:first.duration,controls:first.controls}})()`);
  check('First H.264 video starts and decodes 1280px frames with controls', state.started && !state.paused && state.readyState >= 2 && state.width === 1280 && state.currentTime > 0.15 && state.duration > 0 && state.controls && mediaRequests.some(url => url.includes('/assets/videos/')), {state, mediaRequests});
  state = await evaluate(`(async()=>{const cards=[...document.querySelectorAll('#videoGrid .video-card')];const first=window.__qaFirstVideo,second=cards[1].querySelector('video');window.__qaSecondVideo=second;const playing=new Promise(resolve=>{const timer=setTimeout(()=>resolve(false),20000);second.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});cards[1].querySelector('.video-play').click();const started=await playing;await new Promise(r=>setTimeout(r,250));return {started,firstPaused:first.paused,secondPaused:second.paused,secondSrc:second.getAttribute('src'),secondTime:second.currentTime,firstTime:first.currentTime}})()`);
  check('Starting a second clip pauses the first', state.started && state.firstPaused && !state.secondPaused && state.secondSrc, state);
  state = await evaluate(`(()=>{const first=window.__qaFirstVideo,second=window.__qaSecondVideo,firstTime=first.currentTime,secondTime=second.currentTime;document.querySelector('#language').click();return {lang:document.documentElement.lang,firstSame:first===document.querySelectorAll('#videoGrid video')[0],secondSame:second===document.querySelectorAll('#videoGrid video')[1],firstBefore:firstTime,firstAfter:first.currentTime,secondBefore:secondTime,secondAfter:second.currentTime,labels:[...document.querySelectorAll('#videoGrid .video-card h3')].map(x=>x.textContent),aria:[...document.querySelectorAll('#videoGrid video')].map(x=>x.getAttribute('aria-label')),expectedEnglish:window.ATOM_VIDEOS.map(x=>x.title.en)}})()`);
  check('Language switch preserves video elements and playback position', state.lang === 'en' && state.firstSame && state.secondSame && Math.abs(state.firstAfter - state.firstBefore) < 0.05 && Math.abs(state.secondAfter - state.secondBefore) < 0.25 && state.labels.every((label,i)=>label===state.expectedEnglish[i] && state.aria[i]===label), state);
  await evaluate("document.documentElement.style.scrollBehavior='auto';scrollTo({top:document.documentElement.scrollHeight,behavior:'instant'});new Promise(r=>setTimeout(r,1200))");
  state = await evaluate(`(()=>{const r=window.__qaSecondVideo.getBoundingClientRect();return {paused:window.__qaSecondVideo.paused,scroll:document.documentElement.scrollHeight,top:scrollY,videoTop:r.top,videoBottom:r.bottom,viewport:innerHeight,outOfView:r.bottom<=0||r.top>=innerHeight}})()`);
  check('Scrolling the active clip out of view pauses it', state.paused && state.outOfView && state.top > 0, state);
  for (const clickCount of [2, 1]) {
    await evaluate(`(()=>{for(let i=0;i<${clickCount};i++)document.querySelector('#theme').click()})()`);
    await evaluate("new Promise(r=>setTimeout(r,350))");
    state = await evaluate(`({dark:document.body.classList.contains('dark'),background:getComputedStyle(document.body).backgroundColor})`);
    check(clickCount === 2 ? 'Video page renders in light theme' : 'Video page renders in dark theme', clickCount === 2 ? !state.dark && state.background === 'rgb(244, 242, 235)' : state.dark && state.background === 'rgb(16, 26, 25)', state);
    await evaluate("(async()=>{const s=document.querySelector('.video-section');scrollTo(0,scrollY+s.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
    await screenshot(clickCount === 2 ? 'desktop-cs-videos-light.png' : 'desktop-cs-videos-dark.png');
  }
  await viewport(390, 844);
  await evaluate("(async()=>{const s=document.querySelector('.video-section');scrollTo(0,scrollY+s.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
  state = await evaluate(`({width:innerWidth,scroll:document.documentElement.scrollWidth,cards:document.querySelectorAll('#videoGrid .video-card').length,columns:getComputedStyle(document.querySelector('#videoGrid')).gridTemplateColumns})`);
  check('Mobile 390px video cards have no horizontal overflow', state.width === 390 && state.scroll <= state.width && state.cards === 3, state);
  await screenshot('mobile-390-videos.png');
  await call('Page.navigate', {url: fileSite});
  await evaluate("new Promise(resolve => document.readyState === 'complete' ? resolve() : addEventListener('load', resolve, {once:true}))");
  await new Promise(resolve => setTimeout(resolve, 500));
  state = await evaluate(`({protocol:location.protocol,videos:window.ATOM_VIDEOS?.length||0,cards:document.querySelectorAll('#videoGrid .video-card').length,source:document.querySelector('#videoGrid video')?.getAttribute('src'),poster:document.querySelector('#videoGrid video')?.getAttribute('poster')})`);
  check('Video manifest and poster load from file URL without eager video source', state.protocol === 'file:' && state.videos === 3 && state.cards === 3 && !state.source && state.poster, state);
  for (const width of [390, 320]) {
    await viewport(width, 844);
    state = await evaluate(`({width:innerWidth,scroll:document.documentElement.scrollWidth,nav:getComputedStyle(document.querySelector('nav')).display,links:[...document.querySelectorAll('nav a')].filter(x=>x.getBoundingClientRect().width>0).length})`);
    check(`Mobile ${width}px: no horizontal overflow, navigation visible`, state.scroll <= state.width && state.nav !== 'none' && state.links === 4, state);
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
