// A published entry can load this script from an immutable release directory.
const siteDirectory = new URL('.', document.currentScript.src);
const assetUrl = path => new URL(path, siteDirectory).href;
const photoCreditsUrl = assetUrl('data/photo-credits.html');

const translations={cs:{skip:'Přeskočit na obsah',navExperience:'Prohlížení',navFeatures:'Možnosti',navGallery:'Galerie',navDownload:'Stáhnout ↗',heroTitle:'Fotografie mají<br><em>svůj prostor.</em>',heroLead:'Prohlížejte, vybírejte a upravujte své snímky v prostředí, které nechává vyniknout to podstatné.',heroButton:'Objevit aplikaci',heroExplore:'Prohlédnout možnosti ↓',heroNote:'WINDOWS 64-BIT · VÝVOJOVÁ VERZE',heroCaption:'PROSTOR PRO VAŠE PŘÍBĚHY',introLabel:'POHLED ZBLÍZKA',introTitle:'Od první fotografie<br><em>až po celý příběh.</em>',introText:'Otevřete složku, projděte její obsah a zůstaňte v obraze. Mřížka, filmový pás i oblíbené snímky pomáhají najít přesně ten okamžik, který hledáte.',imageLoading:'Ukázky aplikace se připravují.',showcaseOver:'PROSTOR PRO FOTOGRAFIE',showcaseTitle:'Všechno na svém místě.',showcaseText:'Procházejte složky včetně podsložek, přepínejte zobrazení a vraťte se k oblíbeným fotografiím.',storyLabel:'VÁŠ VLASTNÍ RYTMUS',storyTitle:'Dívejte se<br><em>po svém.</em>',story1Title:'Prezentace, která navazuje',story1:'Spojte více složek, nastavte jejich váhy a pusťte automatické nebo ruční prohlížení. Prezentaci lze pozastavit a navázat na ni. Spuštění a pozastavení je vidět i se skrytým ovládáním.',story2Title:'Detail, který rozhoduje',story2:'Přibližte fotografii, použijte lupu a dolaďte ořez s přichytáváním. Ořez může zůstat nedestruktivní, uložit se trvale nebo do kopie.',story3Title:'Nerušit, prohlížím',story3:'Skryjte rozhraní, používejte gesta a klávesové zkratky a přizpůsobte si vzhled i práci na displejích s různým DPI.',featuresLabel:'MOŽNOSTI',featuresTitle:'Malé nástroje.<br><em>Velký obraz.</em>',featuresIntro:'Vše důležité po ruce, a přitom dost místa na samotné snímky.',galleryLabel:'GALERIE',galleryTitle:'Podívejte se<br><em>do aplikace.</em>',galleryIntro:'Skutečné pohledy do ATomImageViewer. Vyberte náhled pro větší zobrazení.',galleryEmpty:'Ukázky budou brzy k dispozici.',galleryHint:'KLIKNUTÍM ZVĚTŠÍTE · ŠIPKY PRO DALŠÍ SNÍMEK · ESC PRO ZAVŘENÍ',photosLabel:'INSPIRACE',photosTitle:'Každý snímek<br><em>má svůj příběh.</em>',photosIntro:'Ukázkové fotografie použité při představení aplikace.',downloadLabel:'ZAČNĚTE ZDE',downloadTitle:'Vaše fotografie.<br><em>Váš prostor.</em>',downloadText:'ATomImageViewer pro Windows je ve vývoji. Rozhraní je dostupné v češtině a angličtině.',downloadButton:'Stáhnout vývojovou verzi',downloadNote:'WINDOWS x64 · VERZE 0.1.0 · ZIP',footerText:'Vytvořeno pro chvíle, které stojí za pohled.',backTop:'Zpět nahoru ↑',lightboxHint:'← → PROCHÁZET · ESC ZAVŘÍT',all:'Vše',browse:'Prohlížení',edit:'Úpravy',manage:'Správa',privacy:'Soukromí',close:'Zavřít',prev:'Předchozí snímek',next:'Další snímek',theme:'Změnit vzhled',filterFeatures:'Filtr možností',filterGallery:'Filtr galerie',lightbox:'Zvětšený snímek'},en:{skip:'Skip to content',navExperience:'Explore',navFeatures:'Features',navGallery:'Gallery',navDownload:'Download ↗',heroTitle:'Give your photos<br><em>room to breathe.</em>',heroLead:'Browse, select and edit your pictures in a space that lets what matters take centre stage.',heroButton:'Discover the app',heroExplore:'Explore features ↓',heroNote:'WINDOWS 64-BIT · DEVELOPMENT BUILD',heroCaption:'SPACE FOR YOUR STORIES',introLabel:'A CLOSER LOOK',introTitle:'From one photograph<br><em>to the whole story.</em>',introText:'Open a folder and explore its contents. Grid view, filmstrip and favourites help you find the moment you are looking for.',imageLoading:'App screenshots are being prepared.',showcaseOver:'A SPACE FOR PHOTOGRAPHS',showcaseTitle:'Everything in its place.',showcaseText:'Browse folders and subfolders, switch views and return to your favourite photographs.',storyLabel:'AT YOUR OWN PACE',storyTitle:'See things<br><em>your way.</em>',story1Title:'A slideshow that picks up where you left off',story1:'Combine multiple folders, set their weights and browse automatically or manually. Pause your slideshow and resume it later.',story2Title:'The details make the picture',story2:'Zoom in, use the magnifier and refine a crop with snapping. Keep the crop non-destructive, apply it permanently or save a copy.',story3Title:'Just you and your pictures',story3:'Hide the interface, use gestures and keyboard shortcuts, and adjust the appearance for displays with different DPI settings.',featuresLabel:'FEATURES',featuresTitle:'Small tools.<br><em>The bigger picture.</em>',featuresIntro:'The essentials close at hand, with plenty of room for the images themselves.',galleryLabel:'GALLERY',galleryTitle:'Take a look<br><em>inside the app.</em>',galleryIntro:'Actual views of ATomImageViewer. Select a thumbnail to see it larger.',galleryEmpty:'Screenshots will be available soon.',galleryHint:'SELECT TO ENLARGE · ARROW KEYS TO NAVIGATE · ESC TO CLOSE',photosLabel:'INSPIRATION',photosTitle:'Every picture<br><em>has a story.</em>',photosIntro:'Sample photographs used to present the app.',downloadLabel:'START HERE',downloadTitle:'Your photographs.<br><em>Your space.</em>',downloadText:'ATomImageViewer for Windows is in development. The interface is available in Czech and English.',downloadButton:'Download development build',downloadNote:'WINDOWS x64 · VERSION 0.1.0 · ZIP',footerText:'Made for moments worth looking at.',backTop:'Back to top ↑',lightboxHint:'← → NAVIGATE · ESC CLOSE',all:'All',browse:'Browse',edit:'Edit',manage:'Manage',privacy:'Privacy',close:'Close',prev:'Previous image',next:'Next image',theme:'Change appearance',filterFeatures:'Filter features',filterGallery:'Filter gallery',lightbox:'Enlarged screenshot'}};
const features=[['browse','Složky a oblíbené','Folders and favourites','Procházení složek a podsložek, mřížka, filmový pás a oblíbené fotografie.','Browse folders and subfolders with a grid, filmstrip and favourites.'],['browse','Prezentace z více složek','Multi-folder slideshow','Váhy složek, ruční i automatický režim, pozastavení a pokračování; pořadí a index jsou uloženy v SQLite.','Folder weights, manual and automatic modes, pause and resume; ordering and the index are stored in SQLite.'],['edit','Ořez a detail','Crop and detail','Nedestruktivní ořez, trvalé použití nebo kopie, přichytávání, lupa a přiblížení.','Non-destructive crop, permanent application or copy, snapping, magnifier and zoom.'],['edit','Orientace a otočení','Orientation and rotation','Respektuje EXIF orientaci a nabízí otočení fotografie.','Respects EXIF orientation and lets you rotate a photograph.'],['manage','Pořádek v souborech','File management','Přesun, přejmenování a mazání se zpětvzetím a košem; u síťových cest se postup může lišit.','Move, rename and delete with undo and recycle bin support; network paths have a fallback.'],['manage','Schránka a Otevřít v','Clipboard and Open with','Pracujte se schránkou nebo otevřete fotografii v další aplikaci.','Use the clipboard or open a photograph in another application.'],['privacy','Soukromý prostor','Private space','Přístup pomocí PINu nebo Windows Hello. Tato ochrana není šifrování souborů.','Access with a PIN or Windows Hello. This protection does not encrypt files.'],['browse','Ovládání a vzhled','Controls and appearance','Gesta, klávesové zkratky, skrytí rozhraní, motivy a podpora různých DPI.','Gestures, keyboard shortcuts, hidden interface, themes and support for different DPI settings.']];

Object.assign(translations.cs,{organize:'Správa',slideshow:'Prezentace',customize:'Přizpůsobení',heroTitle:'Malý, rychlý a všestranný<br><em>prohlížeč obrázků.</em>',heroLead:'Procházejte složky a galerie, spusťte prezentaci z více složek a upravte ořez fotografií.',heroCaption:'UKÁZKA ROZHRANÍ ATOMIMAGEVIEWER',introTitle:'Složky, náhledy<br><em>a oblíbené fotografie.</em>',showcaseTitle:'Přehledné procházení fotografií.',storyTitle:'Prohlížení a úpravy<br><em>podle vašich potřeb.</em>',story3Title:'Nastavení rozhraní a ovládání',featuresTitle:'Funkce pro prohlížení<br><em>a správu fotografií.</em>',galleryTitle:'Ukázky rozhraní<br><em>aplikace.</em>',photosTitle:'Ukázkové fotografie<br><em>a jejich zdroje.</em>',photosIntro:'Fotografie použité ve snímcích aplikace a jejich licence.',downloadTitle:'Stáhnout<br><em>ATomImageViewer.</em>',footerText:'Prohlížeč fotografií pro Windows od ATomSoft.',detailsLabel:'PODROBNÝ PŘEHLED FUNKCÍ',detailsTitle:'Co všechno aplikace umí',photoCredits:'Zobrazit ukázkové fotografie a jejich autory',galleryProvenance:'Automatické snímky skutečného rozhraní aplikace vykreslené offscreen. <a href="'+photoCreditsUrl+'">Zdroje fotografií a licence</a>.',downloadInstructions:'Rozbalte ZIP a spusťte aplikaci. Zdrojový kód GPL je součástí balíčku.',downloadText:'ATomImageViewer pro Windows je ve vývoji. Rozhraní je dostupné v češtině a angličtině.',unavailable:'Již brzy k dispozici',sourceLicense:'Aplikace je šířena pod licencí GPL.',zoomHero:'Zvětšit snímek aplikace'});
Object.assign(translations.en,{organize:'Organize',slideshow:'Slideshow',customize:'Customize',heroTitle:'A small, fast and versatile<br><em>image viewer.</em>',heroLead:'Browse folders and galleries, play weighted multi-folder slideshows and crop photographs.',heroCaption:'ATOMIMAGEVIEWER INTERFACE',introTitle:'Folders, thumbnails<br><em>and favourites.</em>',showcaseTitle:'Browse your photographs.',storyTitle:'View and edit<br><em>your way.</em>',story3Title:'Interface and controls',featuresTitle:'Tools to view<br><em>and manage photos.</em>',galleryTitle:'Explore the<br><em>app interface.</em>',photosTitle:'Sample photographs<br><em>and their sources.</em>',photosIntro:'Photographs used in the app screenshots and their licences.',downloadTitle:'Download<br><em>ATomImageViewer.</em>',footerText:'A Windows photo viewer by ATomSoft.',detailsLabel:'DETAILED FEATURES',detailsTitle:'What the application can do',photoCredits:'Show sample photographs and their creators',galleryProvenance:'Automated offscreen renders of the actual app interface. <a href="'+photoCreditsUrl+'">Photo credits and licences</a>.',downloadInstructions:'Extract the ZIP and run the application. GPL source code is included in the package.',downloadText:'ATomImageViewer for Windows is in development. The interface is available in Czech and English.',unavailable:'Coming soon',sourceLicense:'The application is licensed under the GPL.',zoomHero:'Enlarge app screenshot'});
Object.assign(translations.cs,{navVideos:'Videa',videosLabel:'VIDEO UKÁZKY',videosTitle:'Video ukázky',videosIntro:'Podívejte se na ovládání a přechody v aplikaci.',videosEmpty:'Video ukázky zatím nejsou k dispozici.',videoPlay:'Přehrát video',videoPrev:'Předchozí video',videoNext:'Další video',videoProvenance:'Automaticky vykreslené ukázky skutečného rozhraní. Beze zvuku. <a href="'+photoCreditsUrl+'">Zdroje fotografií a licence</a>.'});
Object.assign(translations.en,{navVideos:'Videos',videosLabel:'VIDEO DEMOS',videosTitle:'Video demos',videosIntro:'See the app controls and transitions in action.',videosEmpty:'Video demos are not available yet.',videoPlay:'Play video',videoPrev:'Previous video',videoNext:'Next video',videoProvenance:'Automated offscreen renders of the actual interface. No audio. <a href="'+photoCreditsUrl+'">Photo credits and licences</a>.'});
const detailItems=[
[['Podporované formáty','Supported formats'],['JPEG, PNG, WebP, BMP, TIFF a ICO. Prohlížeč přehraje také animované GIF a APNG.','JPEG, PNG, WebP, BMP, TIFF and ICO. The viewer also plays animated GIF and APNG.']],
[['Zobrazení fotografie','Photo display'],['Zobrazení 1:1 nebo přizpůsobení celému plátnu či prostoru mezi panely. Celá obrazovka, plynulé přiblížení a posun. Informační panel ukáže vlastnosti souboru a údaje EXIF.','View at 1:1 or fit the full canvas or the space between panels. Full screen, smooth zoom and pan. The info panel shows file properties and EXIF metadata.']],
[['Prezentace a oblíbené','Slideshows and favourites'],['Vážené složky a priorita oblíbených, ruční či automatický režim, pauza a pokračování s viditelnou odezvou i bez UI. SQLite index uchovává obsah složek a pořadí fotografií. Aplikace si pamatuje pozici v každé složce; pořadí lze znovu zamíchat a vracet se i před začátek aktuální relace.','Weighted folders and favourite priority, manual or automatic mode, pause and resume with visible feedback even while controls are hidden. The SQLite index stores folder contents and photo order. The application remembers the position in each folder; reshuffle explicitly or navigate back before the current session.']],
[['Ořez a otočení','Crop and rotation'],['Ořez JPEG a PNG se sidecar souborem a resetem, přepsáním originálu po potvrzení nebo exportem kopie. Přichytávání hran, lupa, zámek poměru stran a body ovládané myší i klávesnicí po pixelech. Orientace EXIF a otočení JPEG po 90°.','JPEG and PNG crop with a sidecar and reset, confirmed original overwrite or export to a copy. Edge snapping, magnifier, aspect ratio lock and handles controlled pixel by pixel with the mouse or keyboard. EXIF orientation and 90° JPEG rotation.']],
[['Správa souborů','File management'],['Přesun do nedávných i oblíbených složek, přejmenování a mazání do koše s okamžitým vrácením (10 s); pro síťové cesty náhradní postup (30 s). Kopírování obrázku do schránky a Otevřít v s doporučenými aplikacemi.','Move to recent or favourite folders, rename and delete to the recycle bin with immediate undo (10 s); network paths use a fallback (30 s). Copy the image to the clipboard and use Open with recommended applications.']]];
Object.assign(translations.cs,{explorerLabel:'FUNKCE',explorerTitle:'Prohlédněte si funkce aplikace',explorerHint:'Vyberte položku pro náhled',explorerZoom:'Zvětšit snímek',navFeatures:'Funkce',navGallery:'Ukázky',photosTitle:'Ukázkové fotografie',downloadTitle:'Stáhnout ATomImageViewer',footerText:'ATomSoft · Prohlížeč obrázků pro Windows'});
Object.assign(translations.en,{explorerLabel:'FEATURES',explorerTitle:'Explore the app’s features',explorerHint:'Select an item to preview',explorerZoom:'Enlarge screenshot',navFeatures:'Features',navGallery:'Screenshots',photosTitle:'Sample photographs',downloadTitle:'Download ATomImageViewer',footerText:'ATomSoft · Image viewer for Windows'});
Object.assign(translations.cs,{betaDownload:'Stáhnout beta verzi',betaLicense:'Windows 10 nebo 11 (x64) · Veřejná beta verze',heroNote:'WINDOWS · MACOS · LINUX',downloadText:'Rozhraní je dostupné v češtině a angličtině.',macRequirements:'macOS 15 (ověřeno) · Apple Silicon a Intel',linuxRequirements:'Ubuntu 24.04 LTS (x64) · glibc 2.39 nebo novější',platformBuilds:'Testovací sestavení pro macOS a Linux ↗',footerText:'ATomSoft · Prohlížeč obrázků pro Windows, macOS a Linux.'});
Object.assign(translations.en,{betaDownload:'Download beta version',betaLicense:'Windows 10 or 11 (x64) · Public beta',heroNote:'WINDOWS · MACOS · LINUX',downloadText:'The app is available in English and Czech.',macRequirements:'macOS 15 (tested) · Apple Silicon and Intel',linuxRequirements:'Ubuntu 24.04 LTS (x64) · glibc 2.39 or newer',platformBuilds:'Test builds for macOS and Linux ↗',footerText:'ATomSoft · Image viewer for Windows, macOS, and Linux.'});
Object.assign(translations.cs, {
  downloadRelease: 'Stáhnout',
  windowsRequirements: 'Windows 10 nebo 11 (x64)'
});
Object.assign(translations.en, {
  downloadRelease: 'Download',
  windowsRequirements: 'Windows 10 or 11 (x64)'
});

const githubRepo = 'tprochazka/atom-image-viewer';

function renderBuildTime(time) {
  time.textContent = new Intl.DateTimeFormat(navigator.languages, {
    year: 'numeric', month: 'short', day: 'numeric',
    hour: 'numeric', minute: '2-digit',
    timeZone: 'Europe/Prague', timeZoneName: 'short'
  }).format(new Date(time.dateTime));
}

function findLatestDownload(releases, filenames, pinnedBuildTime) {
  return releases.flatMap(release => {
    const tag = release.tag_name;
    const buildTime = release.body?.match(/<!-- atomviewer-build: (\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z) -->/)?.[1];
    if (release.draft || !/^v?\d+\.\d+\.\d+(?:-beta\.[1-9]\d*)?$/.test(tag)
      || !buildTime || !(Date.parse(buildTime) >= pinnedBuildTime)
      || !Number.isFinite(Date.parse(release.published_at))) return [];

    const base = `https://github.com/${githubRepo}/releases/download/${tag}/`;
    const complete = filenames.every(name => release.assets?.some(asset =>
      asset.name === name && asset.state === 'uploaded' && asset.size > 0
      && asset.browser_download_url === new URL(name, base).href));
    return complete ? [{tag, base, buildTime, published: Date.parse(release.published_at), beta: release.prerelease}] : [];
  }).sort((left, right) => right.published - left.published)[0];
}

async function configureDownloads() {
  const platforms = document.querySelector('.download-platforms');
  const platform = navigator.userAgentData?.platform || navigator.platform || '';
  const agent = navigator.userAgent || '';
  // iPadOS may identify itself as a Mac when requesting desktop websites.
  if (!/Android|iPhone|iPad|iPod|CrOS/i.test(agent)) {
    const detected = /^win/i.test(platform) ? 'windows'
      : /^mac/i.test(platform) && (navigator.maxTouchPoints || 0) < 2 ? 'macos'
      : /^linux/i.test(platform) ? 'linux' : null;
    if (detected) platforms.prepend(platforms.querySelector(`[data-platform="${detected}"]`));
  }

  const time = document.querySelector('.release-build time');
  renderBuildTime(time);
  if (!platforms.hasAttribute('data-github-releases')) return;

  const links = [...platforms.querySelectorAll('[data-asset]')];
  try {
    const response = await fetch(`https://api.github.com/repos/${githubRepo}/releases?per_page=10`, {
      headers: {Accept: 'application/vnd.github+json'},
      signal: AbortSignal.timeout(5000)
    });
    if (!response.ok) return;
    const release = findLatestDownload(await response.json(), links.map(link => link.dataset.asset), Date.parse(time.dateTime));
    if (!release) return;

    for (const link of links) link.href = new URL(link.dataset.asset, release.base).href;
    const version = release.tag.replace(/^v/, '');
    document.querySelector('.brand-version').textContent = version;
    document.querySelector('.brand').setAttribute('aria-label', `ATomImageViewer ${version}`);
    document.querySelector('.release-version').textContent = version;
    time.dateTime = release.buildTime;
    renderBuildTime(time);
    if (!release.beta) {
      for (const label of document.querySelectorAll('[data-i18n="betaDownload"]')) {
        label.dataset.i18n = 'downloadRelease';
        label.textContent = tr('downloadRelease');
      }
    }
  } catch {
    // The verified release links and metadata in the HTML remain usable offline.
  }
}

configureDownloads();

// Each leaf retains the detailed feature facts while the overview stays compact.
const explorerCategories = [
 {title:['Prohlížení','Viewing'], summary:['Fotografie, formáty a ovládání zobrazení','Photos, formats and viewing controls'], preview:['Přibližujte, posouvejte a prohlížejte snímky v okně nebo na celé obrazovce.','Zoom, pan and view images in a window or full screen.'], shot:['fullscreen-landscape','folder-grid'], leaves:[
  {title:['Podporované formáty','Supported formats'], body:detailItems[0][1], shot:['fullscreen-landscape','folder-grid']},
  {title:['Zobrazení fotografie','Photo display'], body:detailItems[1][1], shot:['fullscreen-portrait','folder-grid']}]},
 {title:['Galerie a složky','Gallery and folders'], summary:['Mřížka, filmový pás a oblíbené','Grid, filmstrip and favourites'], body:['Přetáhněte fotografii nebo složku do okna. Procházejte strom složek včetně podsložek, hledejte podle názvu a měňte velikost náhledů. Fotografie procházejte v mřížce či na filmovém pásu a označujte je jako oblíbené. Řaďte podle názvu, cesty, data, EXIFu či velikosti, případně náhodně nebo s oblíbenými na začátku. Řazení podle cesty seskupí fotografie podle složek.','Drop a photo or folder onto the window. Browse the folder tree and subfolders, filter by filename and resize thumbnails. Browse in a grid or filmstrip and mark favourites. Sort by name, path, date, EXIF or size, shuffle, or put favourites first. Sorting by path groups photos by folder.'], shot:['folder-grid','favorites-grid']},
 {title:['Prezentace','Slideshow'], summary:['Více složek, váhy a pokračování','Multiple folders, weights and resume'], body:detailItems[2][1], shot:['slideshow-mix']},
 {title:['Úpravy a správa souborů','Editing and file management'], summary:['Ořez, otočení a práce se soubory','Crop, rotate and manage files'], preview:['Dolaďte ořez nebo uspořádejte soubory přímo při prohlížení.','Refine a crop or organise files while browsing.'], shot:['crop'], leaves:[
  {title:['Ořez a otočení','Crop and rotation'], body:detailItems[3][1], shot:['crop']},
  {title:['Správa souborů','File management'], body:detailItems[4][1], shot:['moving','move','favorites-grid']},
  {title:['Kolize při přesunu','Move conflicts'], body:['Při kolizi se zobrazí obě fotografie s rozlišením a datem a synchronním přiblížením. Cíl se nepřepíše potichu.','When a move conflicts, compare both photos with dimensions, dates and synchronized zoom. The destination is not silently overwritten.'], shot:['compare','moving','favorites-grid']}]},
 {title:['Výkon','Performance'], summary:['GPU akcelerace, rychlé otevření a přednačítání','GPU acceleration, fast opening and prefetching'], body:['GPU vykresluje fotografie, zoom a přechody přes OpenGL nebo DirectX 12. U velkých JPEG lze nejprve zobrazit menší náhled. Přednačítání sousedních snímků a adaptivní cache náhledů pomáhají při procházení.','The GPU renders photos, zoom and transitions using OpenGL or DirectX 12. Large JPEGs can show a smaller preview first. Neighbour prefetching and an adaptive thumbnail cache help while browsing.'], note:['Měření vývojové sestavy z 11. 11. 2026. Horní odhad mediánu času do rozpoznatelného snímku byl 360 ms pro JPEG a 352 ms pro PNG. Na i9-13900K proběhlo 15 opakovaných startů na formát bez vyprázdnění systémové cache.','Development-build benchmark, 11 November 2026. The upper estimate for the median time to a recognisable photo was 360 ms for JPEG and 352 ms for PNG. The test ran 15 launches per format on an i9-13900K without clearing the system cache.'], shot:['settings-performance','fullscreen-landscape'], link:['#video-launch','Zhlédnout ukázku spuštění ↓','Watch the launch demo ↓']},
 {title:['Vzhled a přizpůsobení','Appearance and customisation'], summary:['Motivy, barvy, písmo a měřítko','Themes, colours, typography and scaling'], body:['Používejte světlý, tmavý nebo systémový motiv. Vyberte akcent Windows nebo vlastní barvu, změňte velikost písma a měřítko celého rozhraní. Panely mohou být průhledné, zobrazovat se při najetí k okraji nebo zůstat skryté. Animace rozhraní a přechody mezi fotografiemi se nastavují samostatně.','Choose a light, dark or system theme. Pick the Windows accent or a custom colour, adjust font size and scale the entire interface. Panels can be translucent, appear when you move to an edge or stay hidden. Interface animations and photo transitions can be configured separately.'], shot:['settings-light','settings-dark','settings-amber','settings-ocean'], rotate:true},
 {title:['Soukromí','Privacy'], summary:['Chráněné složky a časové odemčení','Protected folders and timed unlock'], body:['Chraňte vybrané složky PINem nebo pomocí Windows Hello. Odemčení lze na 2 minuty až 24 hodin zapamatovat i mezi spuštěními. Ochrana platí uvnitř prohlížeče a fotografie zůstávají ve svých složkách.','Protect selected folders with a PIN or Windows Hello. The app can remember an unlock across launches for 2 minutes to 24 hours. Access protection applies within the viewer, and photographs stay in their original folders.'], shot:['settings-privacy','settings-dark']},
 {title:['Ovládání klávesnicí','Keyboard controls'], summary:['Navigace bez myši a vlastní zkratky','Mouse-free navigation and custom shortcuts'], body:['F6 a Shift+F6 přepínají oblasti okna, Tab prochází ovladače a šipky vybírají fotografie i položky. F4 otevře strom složek, G galerii a F1 nápovědu. Jedné akci lze přiřadit více zkratek a pro prezentaci použít multimediální klávesy.','F6 and Shift+F6 cycle through window regions, Tab moves between controls, and arrow keys navigate photos and items. F4 opens the folder tree, G opens the gallery and F1 shows help. Assign multiple shortcuts to an action and use media keys for slideshows.'], shot:['settings-shortcuts','settings-dark']},
 {title:['Instalace','Installation'], summary:['Pro uživatele, všechny uživatele nebo přenosně','Current user, all users or portable'], body:['Instalujte pro aktuálního uživatele, pro všechny uživatele nebo spusťte přenosnou verzi. Průvodce nabídne zástupce v nabídce Start i na ploše. Aplikaci lze ve Windows nastavit jako výchozí prohlížeč obrázků.','Install for the current user or all users, or run the portable version. Setup offers Start menu and desktop shortcuts. In Windows, the app can be set as the default image viewer.'], shot:['installer']}
];
let explorerActive = {category:0, leaf:null}, explorerOpen = null;
let explorerMenuObserver;
let stopAppearancePreview;
function screenshotUrl(item, thumbnail=false){const localizedAssets=item.localizedAssets?.[lang];const asset=localizedAssets||item;const path=thumbnail && asset.thumbnail ? asset.thumbnail : asset.src;const hash=thumbnail && asset.thumbnail ? asset.thumbnailSha256 : asset.sha256;const url=new URL(assetUrl(path));if(hash)url.searchParams.set('v',hash);return url.href}
function renderExplorer(){
 explorerMenuObserver?.disconnect();
 stopAppearancePreview?.();
 const root=$('#featureExplorer'); root.replaceChildren();
 const choices=document.createElement('div'); choices.className='explorer-choices';
 const stage=document.createElement('div'); stage.className='explorer-stage';
 const intro=document.createElement('div'); intro.className='explorer-copy-stack';
 const footer=document.createElement('div'); footer.className='explorer-copy-stack';
 const imageButton=document.createElement('button'); imageButton.type='button'; imageButton.className='explorer-image';
 const image=document.createElement('img'); imageButton.append(image);
 const nextImage=document.createElement('img');
 nextImage.className='explorer-image-incoming';
 nextImage.alt='';
 nextImage.setAttribute('aria-hidden','true');
 imageButton.append(nextImage);
 const hint=document.createElement('span'); hint.className='explorer-image-hint'; hint.textContent=tr('explorerZoom')+' ↗'; imageButton.append(hint);
 stage.append(intro,imageButton,footer);
 const buttons=[]; let activeShot=null;
 const local=pair=>pair[lang==='cs'?0:1];
 const appearanceHoldMs=1150;
 const appearanceFadeMs=350;
 let appearanceTimer, fade, previewGeneration=0;
 stopAppearancePreview=()=>{
  previewGeneration++;
  clearTimeout(appearanceTimer);
  fade?.cancel();
  nextImage.removeAttribute('src');
 };
 function showShot(shot){
  activeShot=shot;
  image.src=screenshotUrl(shot);
  image.alt=localized(shot.alt)||localized(shot.title);
  imageButton.setAttribute('aria-label',tr('explorerZoom')+': '+localized(shot.title));
 }
 function rotateAppearance(variants,index,generation){
  appearanceTimer=setTimeout(async()=>{
   if(generation!==previewGeneration || reducedMotion.matches) return;
   if(document.hidden || $('#lightbox').open){rotateAppearance(variants,index,generation);return}
   const next=(index+1)%variants.length;
   nextImage.src=screenshotUrl(variants[next]);
   try {
    await nextImage.decode();
    if(generation!==previewGeneration) return;
    fade=nextImage.animate([{opacity:0},{opacity:1}],{duration:appearanceFadeMs,easing:'ease-in-out',fill:'both'});
    await fade.finished;
    if(generation!==previewGeneration) return;
    showShot(variants[next]);
    fade.cancel();
    nextImage.removeAttribute('src');
   } catch {
    if(generation!==previewGeneration) return;
    nextImage.removeAttribute('src');
   }
   rotateAppearance(variants,next,generation);
  },appearanceHoldMs);
 }
 const previews=explorerCategories.map((category,index)=>[category,...(category.leaves||[])].map(item=>{
  const copy=document.createElement('div');
  const kicker=document.createElement('span'); kicker.className='explorer-kicker';
  kicker.textContent=String(index+1).padStart(2,'0')+' / '+String(explorerCategories.length).padStart(2,'0')+' · '+local(category.title);
  const heading=document.createElement('h3'); heading.textContent=local(item.title);
  const description=document.createElement('p'); description.textContent=local(item.body||category.preview||category.summary);
  copy.append(kicker,heading,description);
  intro.append(copy);
  const details=document.createElement('div');
  if(item.note){
   const note=document.createElement('p'); note.className='explorer-note'; note.textContent=local(item.note);
   details.append(note);
  }
  if(item.link){
   const link=document.createElement('a'); link.className='explorer-related text-link';
   link.href=item.link[0]; link.textContent=local(item.link.slice(1));
   details.append(link);
  }
  footer.append(details);
  return [copy,details];
 }));
 let visibleCopy;
 function reserveMenuSpace(){
  const panels=[...choices.querySelectorAll('.explorer-leaves')];
  const heights=panels.map(panel=>panel.getBoundingClientRect().height);
  const openHeight=heights[panels.findIndex(panel=>!panel.hidden)]||0;
  choices.style.setProperty('--explorer-menu-space',Math.max(0,...heights)-openHeight+'px');
 }
 function revealPreview(event){
  if(event.detail>0 && matchMedia('(max-width:800px)').matches){
   stage.scrollIntoView({block:'start',behavior:matchMedia('(prefers-reduced-motion: reduce)').matches?'instant':'smooth'});
  }
 }
 function preview(category,leaf=null){
  stopAppearancePreview();
  explorerActive={category,leaf}; const c=explorerCategories[category], item=c.leaves?.[leaf] ?? c;
  visibleCopy?.forEach(node=>node.inert=true);
  visibleCopy=previews[category][leaf===null?0:leaf+1];
  visibleCopy.forEach(node=>node.inert=false);
  const variants=(item.shot||c.shot).map(id=>shots.find(x=>x.id===id)).filter(Boolean);
  activeShot=variants[0] || shots.find(x=>x.id==='folder-grid');
  imageButton.hidden=!activeShot;
  if(activeShot) showShot(activeShot);
  if(item.rotate && variants.length>1 && !reducedMotion.matches) rotateAppearance(variants,0,previewGeneration);
  buttons.forEach(({button,cIndex,lIndex})=>button.classList.toggle('is-preview',cIndex===category && lIndex===leaf));
 }
 explorerCategories.forEach((c,cIndex)=>{
  const group=document.createElement('div'); group.className='explorer-group';
  const button=document.createElement('button'); button.type='button'; button.className='explorer-category';
  const number=document.createElement('span'); number.className='explorer-number'; number.textContent=String(cIndex+1).padStart(2,'0');
  const copy=document.createElement('span'); copy.className='explorer-category-copy'; const title=document.createElement('strong'); title.textContent=local(c.title); const summary=document.createElement('small'); summary.textContent=local(c.summary); copy.append(title,summary);
  button.append(number,copy);
  buttons.push({button,cIndex,lIndex:null});
  button.addEventListener('pointerenter',e=>{if(e.pointerType==='mouse')preview(cIndex)});
  button.addEventListener('focus',()=>preview(cIndex));
  group.append(button);
  choices.append(group);
  if (!c.leaves?.length) {
   button.addEventListener('click',event=>{preview(cIndex);revealPreview(event)});
   return;
  }

  const panel=document.createElement('div');
  panel.id='explorer-panel-'+cIndex;
  panel.className='explorer-leaves';
  const icon=document.createElement('span');
  icon.className='explorer-toggle';
  icon.setAttribute('aria-hidden','true');
  button.append(icon);
  button.setAttribute('aria-controls',panel.id);
  const setExpanded=(control,open)=>{
   choices.querySelector('#'+control.getAttribute('aria-controls')).hidden=!open;
   control.setAttribute('aria-expanded',String(open));
   control.querySelector('.explorer-toggle').textContent=open?'−':'+';
  };
  group.append(panel);
  setExpanded(button,explorerOpen===cIndex);
  button.addEventListener('click',()=>{
   explorerOpen=panel.hidden?cIndex:null;
   choices.querySelectorAll('[aria-controls]').forEach(other=>{
    const open=other===button && explorerOpen===cIndex;
    setExpanded(other,open);
   });
   reserveMenuSpace();
   preview(cIndex);
  });
  c.leaves.forEach((leaf,lIndex)=>{
   const child=document.createElement('button');
   child.type='button';
   child.className='explorer-leaf';
   child.textContent=local(leaf.title);
   buttons.push({button:child,cIndex,lIndex});
   child.addEventListener('pointerenter',e=>{if(e.pointerType==='mouse')preview(cIndex,lIndex)});
   child.addEventListener('focus',()=>preview(cIndex,lIndex));
   child.addEventListener('click',event=>{preview(cIndex,lIndex);revealPreview(event)});
   panel.append(child);
  });
 });
 imageButton.addEventListener('click',()=>{if(!activeShot)return;galleryFilter='all';renderGallery();const i=visible.findIndex(x=>x.id===activeShot.id);if(i>=0)openImage(i)});
 previews.flat(2).forEach(node=>node.inert=true);
 root.append(choices,stage);
 reserveMenuSpace();
 explorerMenuObserver=new ResizeObserver(reserveMenuSpace);
 choices.querySelectorAll('.explorer-leaves').forEach(panel=>explorerMenuObserver.observe(panel));
 preview(explorerActive.category,explorerActive.leaf);
 $('#heroPhoto').setAttribute('aria-label',tr('zoomHero'));
 document.title=lang==='cs'?'ATomImageViewer — prohlížeč fotografií pro Windows':'ATomImageViewer — photo viewer for Windows';
 document.querySelector('meta[name="description"]').content=lang==='cs'?'Prohlížeč fotografií pro Windows: složky, prezentace a ořez.':'A Windows photo viewer with folder browsing, slideshows and cropping.';
}

const themeStorageKey = 'atom-web-theme';
const languageStorageKey = 'atom-web-lang';
function readPreference(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}
function savePreference(key, value) {
  // Storage restrictions should not stop the current page responding.
  try { localStorage.setItem(key, value); } catch { /* keep the in-memory choice */ }
}
function readTheme() {
  const stored = readPreference(themeStorageKey);
  return stored === 'light' || stored === 'dark' ? stored : 'system';
}

const $=s=>document.querySelector(s); let lang=readPreference(languageStorageKey)==='en'?'en':'cs', theme=readTheme(), featureFilter='all', galleryFilter='all', current=0, visible=[]; const shots=Array.isArray(window.ATOM_SCREENSHOTS)?window.ATOM_SCREENSHOTS:[]; const photos=Array.isArray(window.ATOM_DEMO_PHOTOS)?window.ATOM_DEMO_PHOTOS:[]; const tr=k=>translations[lang][k]||k; const localized=v=>typeof v==='object'&&v?(v[lang]||v.cs||v.en||''):(v||'');
const systemTheme = matchMedia('(prefers-color-scheme: dark)');
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
let themeAnimationTimer;

function applyTheme(animate = false) {
  const root = document.documentElement;
  const dark = theme === 'dark' || (theme === 'system' && systemTheme.matches);
  if (animate && dark !== document.body.classList.contains('dark') && !reducedMotion.matches) {
    root.classList.add('theme-animating');
    clearTimeout(themeAnimationTimer);
    themeAnimationTimer = setTimeout(() => root.classList.remove('theme-animating'), 350);
  }
  document.body.classList.toggle('dark', dark);

  const button = $('#theme');
  const labels = lang === 'cs'
    ? {system: 'systém', light: 'světlý', dark: 'tmavý'}
    : {system: 'system', light: 'light', dark: 'dark'};
  button.title = tr('theme') + ' (' + labels[theme] + ')';
  button.setAttribute('aria-label', button.title);
}
function renderFilters(container,keys,active,select){container.replaceChildren();keys.forEach(k=>{let b=document.createElement('button');b.textContent=tr(k);b.className=k===active?'active':'';b.setAttribute('aria-pressed',String(k===active));b.onclick=()=>select(k);container.append(b)})}
function renderFeatures(){renderFilters($('#featureFilters'),['all','browse','edit','manage','privacy'],featureFilter,k=>{featureFilter=k;renderFeatures()});let grid=$('#featureGrid');grid.replaceChildren();features.filter(x=>featureFilter==='all'||x[0]===featureFilter).forEach((x,i)=>{let a=document.createElement('article');a.className='feature-item';let n=document.createElement('span');n.className='feature-index';n.textContent=String(i+1).padStart(2,'0')+' /';let h=document.createElement('h3');h.textContent=x[lang==='cs'?1:2];let p=document.createElement('p');p.textContent=x[lang==='cs'?3:4];a.append(n,h,p);grid.append(a)})}
function renderGallery(){let galleryShots=shots.filter(x=>x.id!=='photo-strip');let categories=[...new Set(galleryShots.map(x=>x.category).filter(Boolean))];renderFilters($('#galleryFilters'),['all',...categories],galleryFilter,k=>{galleryFilter=k;renderGallery()});visible=galleryShots.filter(x=>galleryFilter==='all'||x.category===galleryFilter);let grid=$('#galleryGrid');grid.replaceChildren();$('#galleryEmpty').hidden=galleryShots.length>0;visible.forEach((x,i)=>{let b=document.createElement('button');b.className='gallery-card';let wrap=document.createElement('div');wrap.className='thumb';let img=document.createElement('img');img.src=screenshotUrl(x,true);img.alt=localized(x.alt)||localized(x.title);img.loading='lazy';wrap.append(img);let title=document.createElement('strong');title.textContent=localized(x.title);let caption=document.createElement('small');caption.textContent=localized(x.description);b.append(wrap,title,caption);b.onclick=()=>openImage(i);grid.append(b)})}
function renderPhotos(){let strip=$('#photoStrip');strip.replaceChildren();photos.forEach(x=>{let f=document.createElement('figure'),img=document.createElement('img'),cap=document.createElement('figcaption');img.src=assetUrl(x.thumbnail||x.src);img.alt=localized(x.alt)||localized(x.title);img.loading='lazy';cap.textContent=[localized(x.title),x.creator].filter(Boolean).join(' · ');if(x.licenseUrl){let l=document.createElement('a');l.href=x.licenseUrl;l.target='_blank';l.rel='noopener noreferrer';l.textContent=' · '+x.license;cap.append(l)}else if(x.license){cap.append(' · '+x.license)}if(x.sourcePage){let a=document.createElement('a');a.href=x.sourcePage;a.target='_blank';a.rel='noopener noreferrer';a.textContent=lang==='cs'?' Zdroj':' Source';cap.append(a)}f.append(img,cap);strip.append(f)});}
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
    if (item.id === 'launch') card.id = 'video-launch';
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'video-frame';
    const image = document.createElement('img');
    image.src = assetUrl(item.poster);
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
  player.src = assetUrl(videos[currentVideo].src);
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
function render(){document.documentElement.lang=lang;document.querySelectorAll('[data-i18n]').forEach(el=>el.innerHTML=tr(el.dataset.i18n));$('#language').textContent=lang==='cs'?'EN':'CZ';$('#language').setAttribute('aria-label',lang==='cs'?'Switch to English':'Přepnout do češtiny');[['#closeLightbox','close'],['#prevImage','prev'],['#nextImage','next'],['#galleryFilters','filterGallery'],['#lightbox','lightbox']].forEach(([s,k])=>$(s).setAttribute('aria-label',tr(k)));document.querySelector('nav').setAttribute('aria-label',lang==='cs'?'Hlavní navigace':'Main navigation');const heroShot=shots.find(x=>x.id==='photo-strip');if(heroShot)$('#heroPhoto img').src=screenshotUrl(heroShot);applyTheme();renderGallery();renderPhotos();renderExplorer();renderVideos();if($('#lightbox').open)updateImage()}
function updateImage(){if(!visible.length)return;current=(current+visible.length)%visible.length;let x=visible[current];$('#lightboxImage').src=screenshotUrl(x);$('#lightboxImage').alt=localized(x.alt)||localized(x.title);$('#lightboxTitle').textContent=localized(x.title);$('#lightboxDescription').textContent=localized(x.description);$('#lightboxCount').textContent=String(current+1).padStart(2,'0')+' / '+String(visible.length).padStart(2,'0')}
function openImage(i){current=i;updateImage();$('#lightbox').showModal()}$('#closeLightbox').onclick=()=>$('#lightbox').close();$('#prevImage').onclick=()=>{current--;updateImage()};$('#nextImage').onclick=()=>{current++;updateImage()};document.addEventListener('keydown',e=>{if(!$('#lightbox').open)return;if(e.key==='ArrowLeft'){$('#prevImage').click();e.preventDefault()}if(e.key==='ArrowRight'){$('#nextImage').click();e.preventDefault()}});let startX=0;$('#lightbox').addEventListener('touchstart',e=>{startX=e.changedTouches[0].clientX},{passive:true});$('#lightbox').addEventListener('touchend',e=>{let dx=e.changedTouches[0].clientX-startX;if(Math.abs(dx)>50){current+=dx<0?1:-1;updateImage()}},{passive:true});$('#language').onclick=()=>{lang=lang==='cs'?'en':'cs';savePreference(languageStorageKey,lang);render()};$('#theme').onclick = () => {
  theme = theme === 'system' ? 'light' : theme === 'light' ? 'dark' : 'system';
  savePreference(themeStorageKey, theme);
  applyTheme(true);
};
$('#heroPhoto').onclick=()=>{visible=shots;let i=visible.findIndex(x=>x.id==='photo-strip');if(i>=0)openImage(i)};systemTheme.addEventListener('change', () => {
  if (theme === 'system') applyTheme(true);
});
addEventListener('storage', event => {
  if (event.key === themeStorageKey || event.key === null) {
    theme = readTheme();
    applyTheme(true);
  }
});
initVideos();
render();
