import fs from 'node:fs/promises';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const endpoint = 'http://127.0.0.1:8782';
const fileSite = pathToFileURL(path.resolve('web/index.html')).href;
const output = path.resolve(process.env.ATOM_WEB_QA_DIR ?? '.local/product-web-uniform-qa');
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
  await call('Page.navigate',{url:process.env.ATOM_WEB_QA_URL ?? fileSite});
  await evaluate("new Promise(resolve => document.readyState === 'complete' ? resolve() : addEventListener('load', resolve, {once:true}))");
  await evaluate("if (document.documentElement.lang !== 'cs') document.querySelector('#language').click()");
  for (const [index, key, code, windowsVirtualKeyCode] of [[1, 'Enter', 'Enter', 13], [0, ' ', 'Space', 32]]) {
    await evaluate(`document.querySelectorAll('#galleryFilters button')[${index}].focus()`);
    for (const type of ['keyDown', 'keyUp']) {
      const text = type === 'keyDown' ? (key === 'Enter' ? '\r' : key) : '';
      await call('Input.dispatchKeyEvent', {type, key, code, text, windowsVirtualKeyCode});
    }
    const filter = await evaluate(`(() => {
      const buttons = document.querySelectorAll('#galleryFilters button');
      const selected = buttons[${index}];
      return {
        focused: document.activeElement === selected,
        pressed: selected.getAttribute('aria-pressed'),
        selectedCount: document.querySelectorAll('#galleryFilters [aria-pressed="true"]').length,
        cards: document.querySelectorAll('#galleryGrid .gallery-card').length
      };
    })()`);
    check(`Gallery retains keyboard focus on ${code}`, filter.focused && filter.pressed === 'true'
      && filter.selectedCount === 1 && filter.cards > 0, filter);
  }
  for (const width of [1440, 390]) {
    await viewport(width, 900);
    const state = await evaluate(`(async()=>{
      const choices=[...document.querySelectorAll('.explorer-category')];
      const stage=document.querySelector('.explorer-stage');
      const image=stage.querySelector('img');
      const data=[];
      for(const button of choices) {
        button.focus();
        await image.decode();
        const box=image.getBoundingClientRect();
        data.push({ title:stage.querySelector('.explorer-copy-stack > :not([inert]) h3').textContent, src:image.src,
          ratio:image.naturalWidth/image.naturalHeight,
          boxRatio:box.width/box.height, width:box.width, focus:document.activeElement===button,
          children:button.hasAttribute('aria-expanded') });
      }
      choices[0].click();
      const first=choices[0].getAttribute('aria-expanded');
      choices[3].click();
      return {data, first, previous:choices[0].getAttribute('aria-expanded'),
        second:choices[3].getAttribute('aria-expanded'), scroll:document.documentElement.scrollWidth};
    })()`);
    check('Consistent complete screenshots and accessible categories '+width,
      state.data.length===9 && state.data.filter(d=>d.children).length===2 &&
      new Set(state.data.map(d=>d.width)).size===1 &&
      state.data.every(d=>d.ratio===1.6 && Math.abs(d.boxRatio-1.6)<0.01 && d.focus) &&
      state.data[4].src.includes('settings-performance') && state.data[6].src.includes('settings-privacy') && state.data[7].src.includes('settings-shortcuts') &&
      state.first==='true' && state.previous==='false' && state.second==='true' && state.scroll<=width,state);
  }
  const touch=await evaluate(`(async()=>{
    const stage=document.querySelector('.explorer-stage');
    const button=document.querySelectorAll('.explorer-category')[2];
    scrollTo({top:0,behavior:'instant'});
    button.dispatchEvent(new MouseEvent('click',{bubbles:true,detail:1}));
    await new Promise(r=>setTimeout(r,800));
    return {top:stage.getBoundingClientRect().top,title:stage.querySelector('.explorer-copy-stack > :not([inert]) h3').textContent};
  })()`);
  check('Mobile activation reveals its preview',Math.abs(touch.top)<=30,touch);
  await viewport(1440, 900);
  const keyboard=await evaluate(`(async()=>{
    const item=document.querySelectorAll('.explorer-category')[7];
    item.focus(); 
    const stage=document.querySelector('.explorer-stage');
    const img=stage.querySelector('img'); await img.decode();
    const copy=stage.querySelector('.explorer-copy-stack > :not([inert]) p').textContent;
    stage.querySelector('.explorer-image').click();
    const zoom=document.querySelector('#lightboxImage').src;
    document.querySelector('#closeLightbox').click();
    document.querySelector('#features').scrollIntoView({behavior:'instant'});
    return {copy,zoom};
  })()`);
  check('Keyboard description and enlarge show the same feature',keyboard.copy.includes('F6') && keyboard.copy.includes('Tab') && keyboard.zoom.includes('settings-shortcuts'),keyboard);
  await screenshot('keyboard-feature-desktop.png');
  const english=await evaluate(`(async()=>{
    if(document.documentElement.lang!=='en') document.querySelector('#language').click();
    document.querySelectorAll('.explorer-category')[7].focus();
    const stage=document.querySelector('.explorer-stage');
    return {title:stage.querySelector('.explorer-copy-stack > :not([inert]) h3').textContent,copy:stage.querySelector('.explorer-copy-stack > :not([inert]) p').textContent};
  })()`);
  check('English keyboard feature',english.title==='Keyboard controls' && english.copy.includes('F6'),english);
  await viewport(1440, 900);
  const appearance = await evaluate(`(async()=>{
    const choices=[...document.querySelectorAll('.explorer-category')];
    const stage=document.querySelector('.explorer-stage');
    const [current,incoming]=stage.querySelectorAll('.explorer-image img');
    const seen=new Set();
    let fades=false;
    choices[5].dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'}));
    const started=performance.now();
    const until=started+6500;
    while(seen.size<4 && performance.now()<until) {
      seen.add(new URL(current.src).pathname.split('/').pop());
      const opacity=Number(getComputedStyle(incoming).opacity);
      fades ||= opacity>0 && opacity<1;
      await new Promise(r=>setTimeout(r,100));
    }
    const duration=performance.now()-started;
    choices[4].focus();
    await new Promise(r=>setTimeout(r,1700));
    return {seen:[...seen],duration,fades,stopped:current.src.includes('settings-performance') && !incoming.hasAttribute('src')};
  })()`);
  check('Four theme screenshots crossfade and stop when leaving Appearance',
    appearance.seen.length===4 && appearance.seen.every(name=>['settings-light.webp','settings-dark.webp','settings-ocean.webp','settings-amber.webp'].includes(name)) && appearance.duration >= 4200 && appearance.duration <= 5900 && appearance.fades && appearance.stopped,appearance);
  const media = (theme, motion) => call('Emulation.setEmulatedMedia', {features:[
    {name:'prefers-color-scheme', value:theme},
    {name:'prefers-reduced-motion', value:motion}
  ]});
  await media('light', 'no-preference');
  const toggle = await evaluate(`(async()=>{
    const button=document.querySelector('#theme');
    const wait=ms=>new Promise(r=>setTimeout(r,ms));
    const afterFrame=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
    while(localStorage.getItem('atom-web-theme')!=='light') button.click();
    await wait(450);
    const surface=document.querySelector('#features');
    const moon=button.querySelector('.theme-moon');
    const before=getComputedStyle(surface).backgroundColor;
    const beforePage=getComputedStyle(document.body).backgroundColor;
    button.click();
    await afterFrame();
    await wait(90);
    const during=getComputedStyle(surface).backgroundColor;
    const duringPage=getComputedStyle(document.body).backgroundColor;
    const opacity=Number(getComputedStyle(moon).opacity);
    const animating=document.documentElement.classList.contains('theme-animating');
    await wait(350);
    return {before, during, after:getComputedStyle(surface).backgroundColor,
      beforePage, duringPage, afterPage:getComputedStyle(document.body).backgroundColor, opacity, animating,
      cleared:!document.documentElement.classList.contains('theme-animating'), stored:localStorage.getItem('atom-web-theme')};
  })()`);
  check('Theme switch interpolates page and section colours and animates the icon',
    toggle.animating && toggle.cleared && toggle.stored==='dark' && toggle.opacity>0 && toggle.opacity<1 &&
    toggle.before!==toggle.during && toggle.during!==toggle.after && toggle.beforePage!==toggle.duringPage &&
    toggle.duringPage!==toggle.afterPage,toggle);
  await media('light','reduce');
  const reduced=await evaluate(`(async()=>{
    const button=document.querySelector('#theme');
    button.click();
    const stage=document.querySelector('.explorer-stage');
    document.querySelectorAll('.explorer-category')[5].focus();
    const image=stage.querySelector('.explorer-image img');
    await image.decode();
    const first=image.src;
    const animating=document.documentElement.classList.contains('theme-animating');
    const dark=document.body.classList.contains('dark');
    // The reduced-motion stylesheet still has a 0.01ms transition. Sample
    // the rendered icon after painting instead of reading its starting value.
    await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
    const iconOpacity=getComputedStyle(button.querySelector('.theme-sun')).opacity;
    await new Promise(r=>setTimeout(r,1700));
    return {animating,dark,iconOpacity,staticImage:image.src===first};
  })()`);
  check('Reduced motion disables theme animation and screenshot rotation',
    !reduced.animating && !reduced.dark && reduced.iconOpacity==='1' && reduced.staticImage,reduced);
  await media('light','no-preference');

  for (const language of ['en', 'cs']) {
    await evaluate(`if (document.documentElement.lang !== '${language}') document.querySelector('#language').click()`);
    for (const width of [1440, 820, 390, 320]) {
      await viewport(width, 900);
      const positions = await evaluate(`(async()=>{
        const buttons=[...document.querySelectorAll('.explorer-category')];
        const stage=document.querySelector('.explorer-stage');
        const image=stage.querySelector('img');
        const gallery=document.querySelector('#gallery');
        const samples=[];
        const record=()=>samples.push({
          nextSection:gallery.getBoundingClientRect().top+scrollY,
          image:image.getBoundingClientRect().top+scrollY,
          activeBlocks:stage.querySelectorAll('.explorer-copy-stack > :not([inert])').length,
          menuHeight:buttons[0].closest('.explorer-choices').getBoundingClientRect().height,
          lastItemVisible:buttons.at(-1).getBoundingClientRect().bottom <=
            buttons[0].closest('.explorer-choices').getBoundingClientRect().bottom + 1
        });
        for(const button of buttons) {
          button.focus();
          record();
          if(button.hasAttribute('aria-expanded')) {
            if(button.getAttribute('aria-expanded')==='false') button.click();
            record();
            for(const leaf of document.getElementById(button.getAttribute('aria-controls')).querySelectorAll('button')) {
              leaf.focus();
              record();
            }
            button.click();
            record();
          }
        }
        const span=key=>Math.max(...samples.map(sample=>sample[key]))-Math.min(...samples.map(sample=>sample[key]));
        return {count:samples.length,nextSectionSpan:span('nextSection'),imageSpan:span('image'),
          menuHeightSpan:span('menuHeight'),
          menuOverflow:getComputedStyle(buttons[0].closest('.explorer-choices')).overflowY,
          lastItemVisible:samples.every(sample=>sample.lastItemVisible),
          copiesVisible:samples.every(sample=>sample.activeBlocks===2)};
      })()`);
      check(`Preview and following section stay still at ${width}px (${language})`,
        positions.count >= 18 && positions.nextSectionSpan < 1 && positions.imageSpan < 1 &&
          positions.menuHeightSpan < 1 && positions.menuOverflow==='visible' &&
          positions.lastItemVisible && positions.copiesVisible,positions);
    }
  }
  for (const width of [1440, 820]) {
    await viewport(width, 900);
    await evaluate("document.querySelectorAll('.explorer-category')[7].focus()");
    await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Tab',code:'Tab',windowsVirtualKeyCode:9});
    await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Tab',code:'Tab',windowsVirtualKeyCode:9});
    const focus=await evaluate(`(()=>{
      const choices=document.querySelector('.explorer-choices');
      return {isLast:document.activeElement===choices.querySelector('.explorer-group:last-child button'),
        innerScroll:choices.scrollTop, last:document.activeElement.textContent.trim()};
    })()`);
    check(`Tab reaches Installation without inner scrolling at ${width}px`,focus.isLast && focus.innerScroll===0,focus);
  }
} catch(e) { check('Browser run',false,String(e)); }
finally {
  await fs.writeFile(path.join(output,'results.json'),JSON.stringify(results,null,2));
  console.log(JSON.stringify({passed:results.filter(r=>r.pass).length,total:results.length,failed:results.filter(r=>!r.pass)}));
  await send('Target.closeTarget',{targetId});
  if (process.argv.includes('--close')) await send('Browser.close');
  ws.close();
}
if(results.some(r=>!r.pass))process.exitCode=1;
