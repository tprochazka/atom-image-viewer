import fs from 'node:fs/promises';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const endpoint = 'http://127.0.0.1:8782';
const site = 'http://127.0.0.1:8781/';
const fileSite = pathToFileURL(path.resolve('web/index.html')).href;
const output = path.resolve(process.env.ATOM_WEB_QA_DIR ?? '.local/product-web-qa');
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
  state = await evaluate(`(async()=>{let paths=[...new Set([...ATOM_SCREENSHOTS.flatMap(x=>[x.src,x.thumbnail]),...ATOM_DEMO_PHOTOS.map(x=>x.src),'assets/brand/app-master.png','assets/brand/app-64.png'])].filter(Boolean);let checked=await Promise.all(paths.map(async p=>{try{return {path:p,status:(await fetch(p)).status}}catch(e){return {path:p,error:String(e)}}}));return {count:checked.length,failed:checked.filter(x=>x.status!==200)}})()`);
  check('Image assets return HTTP 200', state.failed.length === 0, state);
  state = await evaluate(`(()=>{const buttons=[...document.querySelectorAll('.header-cta,.hero-actions .primary,#downloadLink')];return {buttons:buttons.map(b=>({disabled:b.disabled,text:b.textContent,href:b.getAttribute('href')})),obsolete:!!document.querySelector('#releaseInfo,#releaseHash')}})()`);
  check('Download unavailable in English', state.buttons.length === 3 && state.buttons.every(b=>b.disabled && b.text === 'Coming soon' && !b.href) && !state.obsolete, state);
  await evaluate("document.querySelector('#language').click()");
  check('Download unavailable in Czech', await evaluate("[...document.querySelectorAll('.header-cta,.hero-actions .primary,#downloadLink')].every(b=>b.disabled && b.textContent === 'Již brzy k dispozici')"));
  await evaluate("document.querySelector('#language').click()");
  for (const theme of ['light', 'dark']) {
    await viewport(1440, 1000);
    state = await evaluate(`(async()=>{while(localStorage.getItem('atom-web-theme')!=='${theme}')document.querySelector('#theme').click();await new Promise(r=>setTimeout(r,300));const section=document.querySelector('#download');scrollTo({top:section.offsetTop,behavior:'instant'});await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));const panel=section.getBoundingClientRect(),mark=section.querySelector('.download-mark').getBoundingClientRect(),copy=section.querySelector('.download-copy').getBoundingClientRect(),image=getComputedStyle(section.querySelector('.download-mark')).backgroundImage,panelColor=getComputedStyle(section).backgroundColor;return {width:innerWidth,scrollWidth:document.documentElement.scrollWidth,theme:document.body.classList.contains('dark')?'dark':'light',panel:{left:panel.left,right:panel.right,top:panel.top,bottom:panel.bottom},mark:{left:mark.left,right:mark.right,top:mark.top,bottom:mark.bottom},copy:{left:copy.left,right:copy.right,top:copy.top,bottom:copy.bottom},image,panelColor}})()`);
    check(`Download glow and text stay inside panel on desktop ${theme}`, state.theme === theme && state.scrollWidth <= state.width && state.image.includes('radial-gradient(45% 45%') && state.image.includes(state.panelColor) && state.mark.left >= state.panel.left && state.mark.right <= state.panel.right && state.mark.top >= state.panel.top && state.mark.bottom <= state.panel.bottom && state.copy.left >= state.panel.left && state.copy.right <= state.panel.right, state);
    await screenshot(`download-desktop-${theme}.png`);
    await viewport(390, 844);
    state = await evaluate(`(async()=>{const section=document.querySelector('#download'),mark=section.querySelector('.download-mark'),copy=section.querySelector('.download-copy');const r=mark.getBoundingClientRect();scrollTo({top:scrollY+r.top+r.height/2-innerHeight/2,behavior:'instant'});await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));const panel=section.getBoundingClientRect(),box=mark.getBoundingClientRect(),copyBox=copy.getBoundingClientRect(),image=getComputedStyle(mark).backgroundImage,panelColor=getComputedStyle(section).backgroundColor;return {width:innerWidth,scrollWidth:document.documentElement.scrollWidth,theme:document.body.classList.contains('dark')?'dark':'light',overflow:getComputedStyle(section).overflow,panel:{left:panel.left,right:panel.right,top:panel.top,bottom:panel.bottom},mark:{left:box.left,right:box.right,top:box.top,bottom:box.bottom},copy:{left:copyBox.left,right:copyBox.right},image,panelColor}})()`);
    check(`Download glow and text stay inside panel on mobile ${theme}`, state.theme === theme && state.width === 390 && state.scrollWidth <= state.width && state.image.includes('radial-gradient(45% 45%') && state.image.includes(state.panelColor) && state.overflow === 'hidden' && state.mark.left >= state.panel.left && state.mark.right <= state.panel.right && state.mark.top >= state.panel.top && state.mark.bottom <= state.panel.bottom && state.copy.left >= state.panel.left && state.copy.right <= state.panel.right, state);
    await screenshot(`download-mobile-${theme}.png`);
  }
  await evaluate(`(()=>{if(document.documentElement.lang!=='cs')document.querySelector('#language').click()})()`);
  await evaluate("new Promise(r=>setTimeout(r,400))");
  await evaluate("(async()=>{document.documentElement.style.scrollBehavior='auto';const section=document.querySelector('.video-section');scrollTo(0,scrollY+section.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
  state = await evaluate(`(()=>{const cards=[...document.querySelectorAll('#videoGrid .video-card')],items=window.ATOM_VIDEOS||[];return {heading:document.querySelector('[data-i18n=videosTitle]').textContent,count:cards.length,manifest:items.length,firstId:items[0]?.id,labels:cards.map((card,i)=>({id:items[i]?.id,title:card.querySelector('h3').textContent,description:card.querySelector('p').textContent,aria:card.querySelector('.video-frame').getAttribute('aria-label'),expected:items[i]?.title?.cs,poster:card.querySelector('img').getAttribute('src')})),dialog:!!document.querySelector('#videoLightbox'),closed:!document.querySelector('#videoLightbox').open}})()`);
  state.prePlayMp4Requests = mediaRequests.slice();
  check('Launch demo is first; five Czech poster cards have no eager media requests', state.heading === 'Video ukázky' && state.firstId === 'launch' && state.labels[0]?.id === 'launch' && state.count >= 5 && state.count === state.manifest && state.dialog && state.closed && state.labels.every(x => x.title === x.expected && x.aria?.startsWith('Přehrát video:') && x.poster) && state.prePlayMp4Requests.length === 0, {state});
  await screenshot('desktop-cs-videos.png');
  state = await evaluate(`(async()=>{const cards=[...document.querySelectorAll('#videoGrid .video-card')],dialog=document.querySelector('#videoLightbox'),player=document.querySelector('#videoPlayer');window.__qaVideoPlayer=player;const playing=new Promise(resolve=>{const timer=setTimeout(()=>resolve(false),20000);player.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});cards[0].querySelector('.video-frame').click();const opened=dialog.open,started=await playing;await new Promise(r=>setTimeout(r,700));return {opened,started,src:player.getAttribute('src'),paused:player.paused,readyState:player.readyState,width:player.videoWidth,height:player.videoHeight,currentTime:player.currentTime,duration:player.duration,controls:player.controls,title:document.querySelector('#videoLightboxTitle').textContent,focus:document.activeElement.id}})()`);
  check('Poster opens enlarged dialog and plays decoded 1280px video', state.opened && state.started && !state.paused && state.readyState >= 2 && state.width === 1280 && state.currentTime > 0.15 && state.duration > 0 && state.controls && state.src && state.title && mediaRequests.some(url => url.includes('/assets/videos/')), {state, mediaRequests});
  await screenshot('desktop-cs-videos-lightbox.png');
  await call('Input.dispatchKeyEvent', {type:'keyDown', key:'ArrowRight', code:'ArrowRight', windowsVirtualKeyCode:39});
  await call('Input.dispatchKeyEvent', {type:'keyUp', key:'ArrowRight', code:'ArrowRight', windowsVirtualKeyCode:39});
  await evaluate("new Promise(r=>setTimeout(r,500))");
  state = await evaluate(`(()=>({src:window.__qaVideoPlayer.getAttribute('src'),title:document.querySelector('#videoLightboxTitle').textContent,paused:window.__qaVideoPlayer.paused,focus:document.activeElement.id}))()`);
  check('ArrowRight advances and plays next clip from modal controls', state.src !== mediaRequests[0] && !state.paused && state.title && state.focus !== 'videoPlayer', state);
  state = await evaluate(`(async()=>{const player=window.__qaVideoPlayer,firstSrc=player.getAttribute('src'),next=document.querySelector('#nextVideo'),prev=document.querySelector('#prevVideo');let playing=new Promise(resolve=>{const timer=setTimeout(()=>resolve(false),20000);player.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});next.click();let nextStarted=await playing;await new Promise(r=>setTimeout(r,250));let nextSrc=player.getAttribute('src'),nextTitle=document.querySelector('#videoLightboxTitle').textContent,nextPaused=player.paused;playing=new Promise(resolve=>{const timer=setTimeout(()=>resolve(false),20000);player.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});prev.click();let prevStarted=await playing;await new Promise(r=>setTimeout(r,250));return {firstSrc,nextSrc,nextTitle,nextStarted,nextPaused,prevStarted,prevSrc:player.getAttribute('src'),prevPaused:player.paused}})()`);
  check('Next and previous switch clips and autoplay', state.firstSrc !== state.nextSrc && state.nextTitle && state.nextStarted && !state.nextPaused && state.prevStarted && !state.prevPaused && state.prevSrc === state.firstSrc, state);
  state = await evaluate(`(()=>{const player=window.__qaVideoPlayer,time=player.currentTime,index=Number.parseInt(document.querySelector('#videoLightboxCount').textContent,10)-1;document.querySelector('#language').click();return {lang:document.documentElement.lang,same:player===document.querySelector('#videoPlayer'),timeBefore:time,timeAfter:player.currentTime,title:document.querySelector('#videoLightboxTitle').textContent,expected:window.ATOM_VIDEOS[index]?.title.en,description:document.querySelector('#videoLightboxDescription').textContent,expectedDescription:window.ATOM_VIDEOS[index]?.description.en}})()`);
  check('English switch preserves shared player and current position', state.lang === 'en' && state.same && Math.abs(state.timeAfter - state.timeBefore) < 0.05 && state.title === state.expected && state.description === state.expectedDescription, state);
  state = await evaluate(`(async()=>{const player=window.__qaVideoPlayer,items=window.ATOM_VIDEOS,results=[];const waitPlaying=()=>new Promise(resolve=>{if(!player.paused&&player.readyState>=2)return resolve(true);const timer=setTimeout(()=>resolve(false),20000);player.addEventListener('playing',()=>{clearTimeout(timer);resolve(true)},{once:true})});document.querySelector('#prevVideo').click();for(let i=0;i<items.length;i++){const started=await waitPlaying();await new Promise(r=>setTimeout(r,450));results.push({index:i+1,count:items.length,started,src:player.getAttribute('src'),expected:items[i].src,width:player.videoWidth,height:player.videoHeight,time:player.currentTime,title:document.querySelector('#videoLightboxTitle').textContent});document.querySelector('#nextVideo').click()}return results})()`);
  check('Every manifest clip decodes and plays through previous/next navigation', state.length >= 5 && state.every((x,i)=>x.index === i+1 && x.started && x.width === 1280 && x.height === 720 && x.time > 0.1 && x.src.endsWith(x.expected.split('/').pop())), state);
  await evaluate("(async()=>{while(localStorage.getItem('atom-web-theme')!=='dark')document.querySelector('#theme').click();await new Promise(r=>setTimeout(r,350))})()");
  state = await evaluate(`({dark:document.body.classList.contains('dark'),open:document.querySelector('#videoLightbox').open})`);
  check('Video dialog renders with dark theme', state.dark && state.open, state);
  await screenshot('desktop-en-videos-dark-lightbox.png');
  state = await evaluate(`(()=>{const player=window.__qaVideoPlayer,origin=document.querySelectorAll('.video-frame')[0];document.querySelector('#closeVideoLightbox').click();return {closed:!document.querySelector('#videoLightbox').open,paused:player.paused,src:player.getAttribute('src'),focus:document.activeElement===origin}})()`);
  check('X closes, pauses and unloads player, restores poster focus', state.closed && state.paused && !state.src && state.focus, state);
  await evaluate(`(()=>{document.querySelectorAll('.video-frame')[1].focus();document.querySelectorAll('.video-frame')[1].click()})()`);
  await evaluate("new Promise(r=>setTimeout(r,600))");
  await call('Input.dispatchKeyEvent', {type:'keyDown', key:'Escape', code:'Escape', windowsVirtualKeyCode:27});
  await call('Input.dispatchKeyEvent', {type:'keyUp', key:'Escape', code:'Escape', windowsVirtualKeyCode:27});
  state = await evaluate(`(()=>{const p=window.__qaVideoPlayer,origin=document.querySelectorAll('.video-frame')[1];return {closed:!document.querySelector('#videoLightbox').open,paused:p.paused,src:p.getAttribute('src'),focus:document.activeElement===origin}})()`);
  check('Escape closes, unloads and returns focus', state.closed && state.paused && !state.src && state.focus, state);
  await evaluate(`(()=>{document.querySelectorAll('.video-frame')[2].focus();document.querySelectorAll('.video-frame')[2].click()})()`);
  await evaluate("new Promise(r=>setTimeout(r,600))");
  state = await evaluate(`(()=>{const d=document.querySelector('#videoLightbox');d.dispatchEvent(new MouseEvent('click',{bubbles:true}));const p=window.__qaVideoPlayer;return {closed:!d.open,paused:p.paused,src:p.getAttribute('src'),focus:document.activeElement===document.querySelectorAll('.video-frame')[2]}})()`);
  check('Backdrop closes and unloads player with focus restoration', state.closed && state.paused && !state.src && state.focus, state);
  await viewport(390, 844);
  await evaluate("document.querySelectorAll('.video-frame')[0].click();new Promise(r=>setTimeout(r,500))");
  state = await evaluate(`(()=>{const d=document.querySelector('#videoLightbox').getBoundingClientRect(),c=document.querySelector('#closeVideoLightbox').getBoundingClientRect();return {width:innerWidth,height:innerHeight,left:d.left,right:d.right,top:d.top,bottom:d.bottom,closeLeft:c.left,closeRight:c.right,open:document.querySelector('#videoLightbox').open}})()`);
  check('Mobile video dialog stays inside 390px viewport with visible close control', state.open && state.left >= 0 && state.right <= state.width && state.top >= 0 && state.bottom <= state.height && state.closeLeft >= state.left && state.closeRight <= state.right, state);
  await evaluate("document.querySelector('#closeVideoLightbox').click();new Promise(r=>setTimeout(r,250))");
  await viewport(1440, 900);
  for (const clickCount of [2, 1]) {
    const targetTheme = clickCount === 2 ? 'light' : 'dark';
    await evaluate(`(async()=>{while(localStorage.getItem('atom-web-theme')!=='${targetTheme}')document.querySelector('#theme').click();await new Promise(r=>setTimeout(r,350))})()`);
    state = await evaluate(`({dark:document.body.classList.contains('dark'),background:getComputedStyle(document.body).backgroundColor})`);
    check(clickCount === 2 ? 'Video page renders in light theme' : 'Video page renders in dark theme', clickCount === 2 ? !state.dark && state.background === 'rgb(244, 242, 235)' : state.dark && state.background === 'rgb(16, 26, 25)', state);
    await evaluate("(async()=>{const s=document.querySelector('.video-section');scrollTo(0,scrollY+s.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
    await screenshot(clickCount === 2 ? 'desktop-cs-videos-light.png' : 'desktop-cs-videos-dark.png');
  }
  await viewport(390, 844);
  await evaluate("(async()=>{const s=document.querySelector('.video-section');scrollTo(0,scrollY+s.getBoundingClientRect().top);await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))})()");
  state = await evaluate(`({width:innerWidth,scroll:document.documentElement.scrollWidth,cards:document.querySelectorAll('#videoGrid .video-card').length,columns:getComputedStyle(document.querySelector('#videoGrid')).gridTemplateColumns})`);
  check('Mobile 390px video cards have no horizontal overflow', state.width === 390 && state.scroll <= state.width && state.cards >= 5, state);
  await screenshot('mobile-390-videos.png');
  await call('Page.navigate', {url: fileSite});
  await evaluate("new Promise(resolve => document.readyState === 'complete' ? resolve() : addEventListener('load', resolve, {once:true}))");
  await new Promise(resolve => setTimeout(resolve, 500));
  state = await evaluate(`({protocol:location.protocol,videos:window.ATOM_VIDEOS?.length||0,cards:document.querySelectorAll('#videoGrid .video-card').length,source:document.querySelector('#videoPlayer')?.getAttribute('src'),poster:document.querySelector('#videoGrid img')?.getAttribute('src')})`);
  check('Video manifest and poster load from file URL without eager video source', state.protocol === 'file:' && state.videos >= 5 && state.cards === state.videos && !state.source && state.poster, state);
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
