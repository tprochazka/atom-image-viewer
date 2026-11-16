const translations={cs:{skip:'Přeskočit na obsah',navExperience:'Prohlížení',navFeatures:'Možnosti',navGallery:'Galerie',navDownload:'Stáhnout ↗',heroTitle:'Fotografie mají<br><em>svůj prostor.</em>',heroLead:'Prohlížejte, vybírejte a upravujte své snímky v prostředí, které nechává vyniknout to podstatné.',heroButton:'Objevit aplikaci',heroExplore:'Prohlédnout možnosti ↓',heroNote:'WINDOWS 64-BIT · VÝVOJOVÁ VERZE',heroCaption:'PROSTOR PRO VAŠE PŘÍBĚHY',introLabel:'POHLED ZBLÍZKA',introTitle:'Od první fotografie<br><em>až po celý příběh.</em>',introText:'Otevřete složku, projděte její obsah a zůstaňte v obraze. Mřížka, filmový pás i oblíbené snímky pomáhají najít přesně ten okamžik, který hledáte.',imageLoading:'Ukázky aplikace se připravují.',showcaseOver:'PROSTOR PRO FOTOGRAFIE',showcaseTitle:'Všechno na svém místě.',showcaseText:'Procházejte složky včetně podsložek, přepínejte zobrazení a vraťte se k oblíbeným fotografiím.',storyLabel:'VÁŠ VLASTNÍ RYTMUS',storyTitle:'Dívejte se<br><em>po svém.</em>',story1Title:'Prezentace, která navazuje',story1:'Spojte více složek, nastavte jejich váhy a pusťte automatické nebo ruční prohlížení. Prezentaci lze pozastavit a navázat na ni. Spuštění a pozastavení je vidět i se skrytým ovládáním.',story2Title:'Detail, který rozhoduje',story2:'Přibližte fotografii, použijte lupu a dolaďte ořez s přichytáváním. Ořez může zůstat nedestruktivní, uložit se trvale nebo do kopie.',story3Title:'Nerušit, prohlížím',story3:'Skryjte rozhraní, používejte gesta a klávesové zkratky a přizpůsobte si vzhled i práci na displejích s různým DPI.',featuresLabel:'MOŽNOSTI',featuresTitle:'Malé nástroje.<br><em>Velký obraz.</em>',featuresIntro:'Vše důležité po ruce, a přitom dost místa na samotné snímky.',galleryLabel:'GALERIE',galleryTitle:'Podívejte se<br><em>do aplikace.</em>',galleryIntro:'Skutečné pohledy do ATomImageViewer. Vyberte náhled pro větší zobrazení.',galleryEmpty:'Ukázky budou brzy k dispozici.',galleryHint:'KLIKNUTÍM ZVĚTŠÍTE · ŠIPKY PRO DALŠÍ SNÍMEK · ESC PRO ZAVŘENÍ',photosLabel:'INSPIRACE',photosTitle:'Každý snímek<br><em>má svůj příběh.</em>',photosIntro:'Ukázkové fotografie použité při představení aplikace.',downloadLabel:'ZAČNĚTE ZDE',downloadTitle:'Vaše fotografie.<br><em>Váš prostor.</em>',downloadText:'Vyzkoušejte ATomImageViewer pro Windows. Jde o vývojovou verzi; rozhraní samotné aplikace je nyní v češtině.',downloadButton:'Stáhnout vývojovou verzi',downloadNote:'WINDOWS x64 · VERZE 0.1.0 · ZIP',footerText:'Vytvořeno pro chvíle, které stojí za pohled.',backTop:'Zpět nahoru ↑',lightboxHint:'← → PROCHÁZET · ESC ZAVŘÍT',all:'Vše',browse:'Prohlížení',edit:'Úpravy',manage:'Správa',privacy:'Soukromí',close:'Zavřít',prev:'Předchozí snímek',next:'Další snímek',theme:'Změnit vzhled',filterFeatures:'Filtr možností',filterGallery:'Filtr galerie',lightbox:'Zvětšený snímek'},en:{skip:'Skip to content',navExperience:'Explore',navFeatures:'Features',navGallery:'Gallery',navDownload:'Download ↗',heroTitle:'Give your photos<br><em>room to breathe.</em>',heroLead:'Browse, select and edit your pictures in a space that lets what matters take centre stage.',heroButton:'Discover the app',heroExplore:'Explore features ↓',heroNote:'WINDOWS 64-BIT · DEVELOPMENT BUILD',heroCaption:'SPACE FOR YOUR STORIES',introLabel:'A CLOSER LOOK',introTitle:'From one photograph<br><em>to the whole story.</em>',introText:'Open a folder and explore its contents. Grid view, filmstrip and favourites help you find the moment you are looking for.',imageLoading:'App screenshots are being prepared.',showcaseOver:'A SPACE FOR PHOTOGRAPHS',showcaseTitle:'Everything in its place.',showcaseText:'Browse folders and subfolders, switch views and return to your favourite photographs.',storyLabel:'AT YOUR OWN PACE',storyTitle:'See things<br><em>your way.</em>',story1Title:'A slideshow that picks up where you left off',story1:'Combine multiple folders, set their weights and browse automatically or manually. Pause your slideshow and resume it later.',story2Title:'The details make the picture',story2:'Zoom in, use the magnifier and refine a crop with snapping. Keep the crop non-destructive, apply it permanently or save a copy.',story3Title:'Just you and your pictures',story3:'Hide the interface, use gestures and keyboard shortcuts, and adjust the appearance for displays with different DPI settings.',featuresLabel:'FEATURES',featuresTitle:'Small tools.<br><em>The bigger picture.</em>',featuresIntro:'The essentials close at hand, with plenty of room for the images themselves.',galleryLabel:'GALLERY',galleryTitle:'Take a look<br><em>inside the app.</em>',galleryIntro:'Actual views of ATomImageViewer. Select a thumbnail to see it larger.',galleryEmpty:'Screenshots will be available soon.',galleryHint:'SELECT TO ENLARGE · ARROW KEYS TO NAVIGATE · ESC TO CLOSE',photosLabel:'INSPIRATION',photosTitle:'Every picture<br><em>has a story.</em>',photosIntro:'Sample photographs used to present the app.',downloadLabel:'START HERE',downloadTitle:'Your photographs.<br><em>Your space.</em>',downloadText:'Try ATomImageViewer for Windows. This is a development build; the app interface is currently in Czech.',downloadButton:'Download development build',downloadNote:'WINDOWS x64 · VERSION 0.1.0 · ZIP',footerText:'Made for moments worth looking at.',backTop:'Back to top ↑',lightboxHint:'← → NAVIGATE · ESC CLOSE',all:'All',browse:'Browse',edit:'Edit',manage:'Manage',privacy:'Privacy',close:'Close',prev:'Previous image',next:'Next image',theme:'Change appearance',filterFeatures:'Filter features',filterGallery:'Filter gallery',lightbox:'Enlarged screenshot'}};
const features=[['browse','Složky a oblíbené','Folders and favourites','Procházení složek a podsložek, mřížka, filmový pás a oblíbené fotografie.','Browse folders and subfolders with a grid, filmstrip and favourites.'],['browse','Prezentace z více složek','Multi-folder slideshow','Váhy složek, ruční i automatický režim, pozastavení a pokračování; pořadí a index jsou uloženy v SQLite.','Folder weights, manual and automatic modes, pause and resume; ordering and the index are stored in SQLite.'],['edit','Ořez a detail','Crop and detail','Nedestruktivní ořez, trvalé použití nebo kopie, přichytávání, lupa a přiblížení.','Non-destructive crop, permanent application or copy, snapping, magnifier and zoom.'],['edit','Orientace a otočení','Orientation and rotation','Respektuje EXIF orientaci a nabízí otočení fotografie.','Respects EXIF orientation and lets you rotate a photograph.'],['manage','Pořádek v souborech','File management','Přesun, přejmenování a mazání se zpětvzetím a košem; u síťových cest se postup může lišit.','Move, rename and delete with undo and recycle bin support; network paths have a fallback.'],['manage','Schránka a Otevřít v','Clipboard and Open with','Pracujte se schránkou nebo otevřete fotografii v další aplikaci.','Use the clipboard or open a photograph in another application.'],['privacy','Soukromý prostor','Private space','Přístup pomocí PINu nebo Windows Hello. Tato ochrana není šifrování souborů.','Access with a PIN or Windows Hello. This protection does not encrypt files.'],['browse','Ovládání a vzhled','Controls and appearance','Gesta, klávesové zkratky, skrytí rozhraní, motivy a podpora různých DPI.','Gestures, keyboard shortcuts, hidden interface, themes and support for different DPI settings.']];

Object.assign(translations.cs,{organize:'Správa',slideshow:'Prezentace',customize:'Přizpůsobení',heroTitle:'Malý, rychlý a všestranný<br><em>prohlížeč obrázků.</em>',heroLead:'Procházejte složky a galerie, spusťte prezentaci z více složek a upravte ořez fotografií.',heroCaption:'UKÁZKA ROZHRANÍ ATOMIMAGEVIEWER',introTitle:'Složky, náhledy<br><em>a oblíbené fotografie.</em>',showcaseTitle:'Přehledné procházení fotografií.',storyTitle:'Prohlížení a úpravy<br><em>podle vašich potřeb.</em>',story3Title:'Nastavení rozhraní a ovládání',featuresTitle:'Funkce pro prohlížení<br><em>a správu fotografií.</em>',galleryTitle:'Ukázky rozhraní<br><em>aplikace.</em>',photosTitle:'Ukázkové fotografie<br><em>a jejich zdroje.</em>',photosIntro:'Fotografie použité ve snímcích aplikace a jejich licence.',downloadTitle:'Stáhnout<br><em>ATomImageViewer.</em>',footerText:'Prohlížeč fotografií pro Windows od ATomSoft.',detailsLabel:'PODROBNÝ PŘEHLED FUNKCÍ',detailsTitle:'Co všechno aplikace umí',photoCredits:'Zobrazit ukázkové fotografie a jejich autory',galleryProvenance:'Automatické snímky skutečného rozhraní aplikace vykreslené offscreen. <a href="data/photo-credits.html">Zdroje fotografií a licence</a>.',downloadInstructions:'Rozbalte ZIP a spusťte aplikaci. Zdrojový kód GPL je součástí balíčku.',unavailable:'Lokální balíček zatím není k dispozici',zoomHero:'Zvětšit snímek aplikace'});
Object.assign(translations.en,{organize:'Organize',slideshow:'Slideshow',customize:'Customize',heroTitle:'A small, fast and versatile<br><em>image viewer.</em>',heroLead:'Browse folders and galleries, play weighted multi-folder slideshows and crop photographs.',heroCaption:'ATOMIMAGEVIEWER INTERFACE',introTitle:'Folders, thumbnails<br><em>and favourites.</em>',showcaseTitle:'Browse your photographs.',storyTitle:'View and edit<br><em>your way.</em>',story3Title:'Interface and controls',featuresTitle:'Tools to view<br><em>and manage photos.</em>',galleryTitle:'Explore the<br><em>app interface.</em>',photosTitle:'Sample photographs<br><em>and their sources.</em>',photosIntro:'Photographs used in the app screenshots and their licences.',downloadTitle:'Download<br><em>ATomImageViewer.</em>',footerText:'A Windows photo viewer by ATomSoft.',detailsLabel:'DETAILED FEATURES',detailsTitle:'What the application can do',photoCredits:'Show sample photographs and their creators',galleryProvenance:'Automated offscreen renders of the actual app interface. <a href="data/photo-credits.html">Photo credits and licences</a>.',downloadInstructions:'Extract the ZIP and run the application. GPL source code is included in the package.',unavailable:'Local package is not available yet',zoomHero:'Enlarge app screenshot'});
Object.assign(translations.cs,{navVideos:'Videa',videosLabel:'VIDEO UKÁZKY',videosTitle:'Video ukázky',videosIntro:'Podívejte se na ovládání a přechody v aplikaci.',videosEmpty:'Video ukázky zatím nejsou k dispozici.',videoPlay:'Přehrát video',videoPrev:'Předchozí video',videoNext:'Další video',videoProvenance:'Automaticky vykreslené ukázky skutečného rozhraní. Beze zvuku. <a href="data/photo-credits.html">Zdroje fotografií a licence</a>.'});
Object.assign(translations.en,{navVideos:'Videos',videosLabel:'VIDEO DEMOS',videosTitle:'Video demos',videosIntro:'See the app controls and transitions in action.',videosEmpty:'Video demos are not available yet.',videoPlay:'Play video',videoPrev:'Previous video',videoNext:'Next video',videoProvenance:'Automated offscreen renders of the actual interface. No audio. <a href="data/photo-credits.html">Photo credits and licences</a>.'});
const detailItems=[
[['Formáty a řazení','Formats and sorting'],['JPEG, PNG, WebP, GIF a APNG včetně animací, BMP, TIFF a ICO. Řazení podle názvu, změny, vytvoření, EXIF, velikosti, náhodně nebo podle oblíbených.','JPEG, PNG, WebP, GIF and APNG including animations, BMP, TIFF and ICO. Sort by name, modification, creation, EXIF, size, random order or favourites.']],
[['Zobrazení a výkon','Viewing and performance'],['Přizpůsobení oknu, 1:1, celá obrazovka, přiblížení a posun; zapamatování zobrazení. Náhledy velkých JPEG, přednačítání sousedů a adaptivní cache. Konfigurovatelný renderer OpenGL nebo DX12. Galerie mění počet celých sloupců a drží stejné okraje; filmový pás zvýrazňuje aktivní fotografii září.','Fit to window, 1:1, full screen, zoom and pan, with remembered view. Scaled previews for large JPEGs, neighbour prefetch and adaptive cache. Configurable OpenGL or DX12 renderer. Gallery zoom uses whole columns with equal margins; the filmstrip highlights the current photo with a soft glow.']],
[['Prezentace a oblíbené','Slideshows and favourites'],['Vážené složky a priorita oblíbených, ruční či automatický režim, pauza a pokračování s viditelnou odezvou i bez UI. SQLite index uchovává obsah složek a pořadí fotografií. Aplikace si pamatuje pozici v každé složce; pořadí lze znovu zamíchat a vracet se i před začátek aktuální relace.','Weighted folders and favourite priority, manual or automatic mode, pause and resume with visible feedback even while controls are hidden. The SQLite index stores folder contents and photo order. The application remembers the position in each folder; reshuffle explicitly or navigate back before the current session.']],
[['Ořez a otočení','Crop and rotation'],['Ořez JPEG a PNG se sidecar souborem a resetem, přepsáním originálu po potvrzení nebo exportem kopie. Přichytávání hran, lupa, zámek poměru stran a body ovládané myší i klávesnicí po pixelech. Orientace EXIF a otočení JPEG po 90°.','JPEG and PNG crop with a sidecar and reset, confirmed original overwrite or export to a copy. Edge snapping, magnifier, aspect ratio lock and handles controlled pixel by pixel with the mouse or keyboard. EXIF orientation and 90° JPEG rotation.']],
[['Správa souborů','File management'],['Přesun s posledními cíli, přejmenování a mazání do koše s okamžitým vrácením (10 s); pro síťové cesty náhradní postup (30 s). Kopírování obrázku do schránky a Otevřít v s doporučenými aplikacemi.','Move with recent destinations, rename and delete to the recycle bin with immediate undo (10 s); network paths use a fallback (30 s). Copy the image to the clipboard and use Open with recommended applications.']],
[['Ovládání, vzhled a soukromí','Controls, appearance and privacy'],['Více zkratek pro akci, multimediální klávesy, vodorovné kolečko a gesta. F4 otevře strom složek, Tab přepíná oblasti a šipky vybírají prvky. Motivy, barva Windows nebo vlastní barva, písmo, měřítko a průhlednost. PIN nebo Windows Hello, je-li dostupné; nejde o šifrování souborů.','Multiple shortcuts per action, media keys, horizontal wheel and gestures. F4 opens the folder tree, Tab moves between regions and arrow keys navigate controls. Themes, Windows accent or custom colour, font, UI scale and transparency. PIN or Windows Hello when available; this does not encrypt files.']]];
let detailActive = 0;
const detailScreens = ['folder-grid', 'photo-strip', 'slideshow-mix', 'crop', 'favorites-grid', 'settings-dark'];
function renderDetails() {
  const list = $('#detailsList');
  list.replaceChildren();
  list.className = 'details-layout';
  const choices = document.createElement('div');
  choices.className = 'details-choices';
  const preview = document.createElement('div');
  preview.className = 'details-preview';
  const index = document.createElement('span');
  index.className = 'details-preview-index';
  const title = document.createElement('h3');
  const description = document.createElement('p');
  const imageButton = document.createElement('button');
  imageButton.className = 'details-preview-image';
  const image = document.createElement('img');
  imageButton.append(image);
  preview.append(index, title, description, imageButton);
  const buttons = detailItems.map(([heading], i) => {
    const button = document.createElement('button');
    button.className = 'details-choice';
    button.type = 'button';
    const number = document.createElement('span');
    number.textContent = String(i + 1).padStart(2, '0');
    const label = document.createElement('span');
    label.textContent = heading[lang === 'cs' ? 0 : 1];
    const arrow = document.createElement('span');
    arrow.textContent = '↗';
    arrow.setAttribute('aria-hidden', 'true');
    button.append(number, label, arrow);
    button.addEventListener('pointerenter', event => { if (event.pointerType === 'mouse') select(i); });
    button.addEventListener('focus', () => select(i));
    button.addEventListener('click', () => select(i));
    choices.append(button);
    return button;
  });
  function select(i) {
    detailActive = i;
    const [heading, body] = detailItems[i];
    const shot = shots.find(item => item.id === detailScreens[i]);
    buttons.forEach((button, n) => button.setAttribute('aria-pressed', String(n === i)));
    index.textContent = String(i + 1).padStart(2, '0') + ' / 06';
    title.textContent = heading[lang === 'cs' ? 0 : 1];
    description.textContent = body[lang === 'cs' ? 0 : 1];
    if (shot) {
      image.src = shot.thumbnail || shot.src;
      image.alt = localized(shot.alt) || localized(shot.title);
      imageButton.hidden = false;
      imageButton.setAttribute('aria-label', (lang === 'cs' ? 'Zvětšit snímek: ' : 'Enlarge screenshot: ') + localized(shot.title));
    } else {
      imageButton.hidden = true;
    }
  }
  imageButton.addEventListener('click', () => {
    galleryFilter = 'all';
    renderGallery();
    const i = visible.findIndex(item => item.id === detailScreens[detailActive]);
    if (i >= 0) openImage(i);
  });
  list.append(choices, preview);
  select(detailActive);
  $('#heroPhoto').setAttribute('aria-label', tr('zoomHero'));
  document.title = lang === 'cs' ? 'ATomImageViewer — prohlížeč fotografií pro Windows' : 'ATomImageViewer — photo viewer for Windows';
  document.querySelector('meta[name="description"]').content = lang === 'cs' ? 'Prohlížeč fotografií pro Windows: složky, prezentace a ořez.' : 'A Windows photo viewer with folder browsing, slideshows and cropping.';
}

function renderRelease(){let r=window.ATOM_RELEASE,link=$('#downloadLink');if(r&&r.available&&r.filename){link.href='downloads/'+encodeURIComponent(r.filename);link.removeAttribute('aria-disabled');$('#releaseInfo').textContent='WINDOWS x64 · '+r.version+' · ZIP · '+(r.bytes/1048576).toFixed(1)+' MB';$('#releaseHash').textContent='SHA-256: '+r.sha256}else{link.removeAttribute('href');link.setAttribute('aria-disabled','true');$('#releaseInfo').textContent=tr('unavailable');$('#releaseHash').textContent=''}}


const $=s=>document.querySelector(s); let lang=localStorage.getItem('atom-web-lang')||'cs', theme=localStorage.getItem('atom-web-theme')||'system', featureFilter='all', galleryFilter='all', current=0, visible=[]; const shots=Array.isArray(window.ATOM_SCREENSHOTS)?window.ATOM_SCREENSHOTS:[]; const photos=Array.isArray(window.ATOM_DEMO_PHOTOS)?window.ATOM_DEMO_PHOTOS:[]; const tr=k=>translations[lang][k]||k; const localized=v=>typeof v==='object'&&v?(v[lang]||v.cs||v.en||''):(v||'');
function applyTheme(){document.body.classList.toggle('dark',theme==='dark'||(theme==='system'&&matchMedia('(prefers-color-scheme: dark)').matches));$('#theme').title=tr('theme')+' ('+({system:lang==='cs'?'systém':'system',light:lang==='cs'?'světlý':'light',dark:lang==='cs'?'tmavý':'dark'}[theme])+')';$('#theme').setAttribute('aria-label',$('#theme').title)}
function renderFilters(container,keys,active,select){container.replaceChildren();keys.forEach(k=>{let b=document.createElement('button');b.textContent=tr(k);b.className=k===active?'active':'';b.setAttribute('aria-pressed',String(k===active));b.onclick=()=>select(k);container.append(b)})}
function renderFeatures(){renderFilters($('#featureFilters'),['all','browse','edit','manage','privacy'],featureFilter,k=>{featureFilter=k;renderFeatures()});let grid=$('#featureGrid');grid.replaceChildren();features.filter(x=>featureFilter==='all'||x[0]===featureFilter).forEach((x,i)=>{let a=document.createElement('article');a.className='feature-item';let n=document.createElement('span');n.className='feature-index';n.textContent=String(i+1).padStart(2,'0')+' /';let h=document.createElement('h3');h.textContent=x[lang==='cs'?1:2];let p=document.createElement('p');p.textContent=x[lang==='cs'?3:4];a.append(n,h,p);grid.append(a)})}
function renderGallery(){let categories=[...new Set(shots.map(x=>x.category).filter(Boolean))];renderFilters($('#galleryFilters'),['all',...categories],galleryFilter,k=>{galleryFilter=k;renderGallery()});visible=shots.filter(x=>galleryFilter==='all'||x.category===galleryFilter);let grid=$('#galleryGrid');grid.replaceChildren();$('#galleryEmpty').hidden=shots.length>0;visible.forEach((x,i)=>{let b=document.createElement('button');b.className='gallery-card';let wrap=document.createElement('div');wrap.className='thumb';let img=document.createElement('img');img.src=x.thumbnail||x.src;img.alt=localized(x.alt)||localized(x.title);img.loading='lazy';wrap.append(img);let title=document.createElement('strong');title.textContent=localized(x.title);let caption=document.createElement('small');caption.textContent=localized(x.description);b.append(wrap,title,caption);b.onclick=()=>openImage(i);grid.append(b)})}
function renderPhotos(){let strip=$('#photoStrip');strip.replaceChildren();photos.forEach(x=>{let f=document.createElement('figure'),img=document.createElement('img'),cap=document.createElement('figcaption');img.src=x.thumbnail||x.src;img.alt=localized(x.alt)||localized(x.title);img.loading='lazy';cap.textContent=[localized(x.title),x.creator].filter(Boolean).join(' · ');if(x.licenseUrl){let l=document.createElement('a');l.href=x.licenseUrl;l.target='_blank';l.rel='noopener noreferrer';l.textContent=' · '+x.license;cap.append(l)}else if(x.license){cap.append(' · '+x.license)}if(x.sourcePage){let a=document.createElement('a');a.href=x.sourcePage;a.target='_blank';a.rel='noopener noreferrer';a.textContent=lang==='cs'?' Zdroj':' Source';cap.append(a)}f.append(img,cap);strip.append(f)});}
const videos = Array.isArray(window.ATOM_VIDEOS) ? window.ATOM_VIDEOS.filter(video => video && video.src && video.poster) : [];
const videoCards = [];
let currentVideo = 0, videoOrigin = null;
function initVideos() {
  const grid = $('#videoGrid');
  const dialog = $('#videoLightbox');
  const player = $('#videoPlayer');
  $('#videoEmpty').hidden = videos.length > 0;
  videos.forEach((item, index) => {
    const card = document.createElement('article');
    card.className = 'video-card';
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'video-frame';
    const image = document.createElement('img');
    image.src = item.poster;
    image.alt = '';
    image.loading = 'lazy';
    if (item.width && item.height) image.style.aspectRatio = `${item.width} / ${item.height}`;
    const play = document.createElement('span');
    play.className = 'video-play';
    play.setAttribute('aria-hidden', 'true');
    play.textContent = '▶';
    button.append(image, play);
    button.addEventListener('click', () => {
      videoOrigin = button;
      currentVideo = index;
      dialog.showModal();
      showVideo();
    });
    const title = document.createElement('h3');
    const description = document.createElement('p');
    card.append(button, title, description);
    grid.append(card);
    videoCards.push({item, button, title, description});
  });
  function closeVideo() {
    player.pause();
    player.removeAttribute('src');
    player.load();
    dialog.close();
    if (videoOrigin) videoOrigin.focus();
  }
  $('#closeVideoLightbox').addEventListener('click', closeVideo);
  dialog.addEventListener('cancel', event => { event.preventDefault(); closeVideo(); });
  $('#prevVideo').addEventListener('click', () => { currentVideo = (currentVideo - 1 + videos.length) % videos.length; showVideo(); });
  $('#nextVideo').addEventListener('click', () => { currentVideo = (currentVideo + 1) % videos.length; showVideo(); });
  dialog.addEventListener('keydown', event => {
    if (event.defaultPrevented || document.activeElement === player || event.target === player) return;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      $(event.key === 'ArrowLeft' ? '#prevVideo' : '#nextVideo').click();
      event.preventDefault();
    }
  });
  dialog.addEventListener('click', event => { if (event.target === dialog) closeVideo(); });
}
function showVideo() {
  const player = $('#videoPlayer');
  player.pause();
  player.src = videos[currentVideo].src;
  renderVideoCaption();
  player.play().catch(() => {});
}
function renderVideoCaption() {
  const item = videos[currentVideo];
  if (!item) return;
  $('#videoLightboxCount').textContent = String(currentVideo + 1).padStart(2, '0') + ' / ' + String(videos.length).padStart(2, '0');
  $('#videoLightboxTitle').textContent = localized(item.title);
  $('#videoLightboxDescription').textContent = localized(item.description);
  $('#videoPlayer').setAttribute('aria-label', localized(item.title));
}
function renderVideos() {
  videoCards.forEach(({item, button, title, description}) => {
    title.textContent = localized(item.title);
    description.textContent = localized(item.description);
    button.setAttribute('aria-label', tr('videoPlay') + ': ' + localized(item.title));
  });
  $('#closeVideoLightbox').setAttribute('aria-label', tr('close'));
  $('#prevVideo').setAttribute('aria-label', tr('videoPrev'));
  $('#nextVideo').setAttribute('aria-label', tr('videoNext'));
  if ($('#videoLightbox').open) renderVideoCaption();
}
function renderShowcase(){if(shots[0]){let img=document.createElement('img');img.src=shots[0].src;img.alt=localized(shots[0].alt)||localized(shots[0].title);$('#showcaseImage').replaceChildren(img)}}
function render(){document.documentElement.lang=lang;document.querySelectorAll('[data-i18n]').forEach(el=>el.innerHTML=tr(el.dataset.i18n));$('#language').textContent=lang==='cs'?'EN':'CZ';$('#language').setAttribute('aria-label',lang==='cs'?'Switch to English':'Přepnout do češtiny');[['#closeLightbox','close'],['#prevImage','prev'],['#nextImage','next'],['#featureFilters','filterFeatures'],['#galleryFilters','filterGallery'],['#lightbox','lightbox']].forEach(([s,k])=>$(s).setAttribute('aria-label',tr(k)));document.querySelector('nav').setAttribute('aria-label',lang==='cs'?'Hlavní navigace':'Main navigation');applyTheme();renderFeatures();renderGallery();renderPhotos();renderShowcase();renderDetails();renderRelease();renderVideos();if($('#lightbox').open)updateImage()}
function updateImage(){if(!visible.length)return;current=(current+visible.length)%visible.length;let x=visible[current];$('#lightboxImage').src=x.src;$('#lightboxImage').alt=localized(x.alt)||localized(x.title);$('#lightboxTitle').textContent=localized(x.title);$('#lightboxDescription').textContent=localized(x.description);$('#lightboxCount').textContent=String(current+1).padStart(2,'0')+' / '+String(visible.length).padStart(2,'0')}
function openImage(i){current=i;updateImage();$('#lightbox').showModal()}$('#closeLightbox').onclick=()=>$('#lightbox').close();$('#prevImage').onclick=()=>{current--;updateImage()};$('#nextImage').onclick=()=>{current++;updateImage()};document.addEventListener('keydown',e=>{if(!$('#lightbox').open)return;if(e.key==='ArrowLeft'){$('#prevImage').click();e.preventDefault()}if(e.key==='ArrowRight'){$('#nextImage').click();e.preventDefault()}});let startX=0;$('#lightbox').addEventListener('touchstart',e=>{startX=e.changedTouches[0].clientX},{passive:true});$('#lightbox').addEventListener('touchend',e=>{let dx=e.changedTouches[0].clientX-startX;if(Math.abs(dx)>50){current+=dx<0?1:-1;updateImage()}},{passive:true});$('#language').onclick=()=>{lang=lang==='cs'?'en':'cs';localStorage.setItem('atom-web-lang',lang);render()};$('#theme').onclick=()=>{theme=theme==='system'?'light':theme==='light'?'dark':'system';localStorage.setItem('atom-web-theme',theme);applyTheme()};$('#heroPhoto').onclick=()=>{galleryFilter='all';renderGallery();let i=visible.findIndex(x=>x.id==='photo-strip');if(i>=0)openImage(i)};matchMedia('(prefers-color-scheme: dark)').addEventListener('change',applyTheme);initVideos();render();
