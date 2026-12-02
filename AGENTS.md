# ATomImageViewer project workflow

## Release after testing

- After completing a code change and its relevant successful checks, automatically build and deploy the release with `Build-Release.ps1` to `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe`. The user explicitly requested this as the normal workflow; do not ask for routine release approval again.
- The user has authorized gracefully closing this viewer when required for an update. Preserve its settings, close it normally, and update the stable installation and Start menu shortcut. Do not force-kill the viewer or touch unrelated applications as part of this rule.
- Verify that the installed executable matches the built/package executable. Report the actual deployment status and any remaining runtime limitations; a successful build alone is not a deployment.
- If a real blocker prevents safe deployment, finish the package and report the blocker clearly instead of claiming that the installed application is current.
- Documentation-only changes do not require rebuilding an unchanged executable.

## Website releases

- Whenever publishing a new beta executable on the product website, update the version next to the app name in the header and the version and build timestamp below the download button in `web/index.html`. Use the version and timestamp of the exact executable being published. Keep the timestamp formatted according to the browser's locale. Publish the updated page with the executable and verify that both version labels match the downloadable build.

## Project records

- Keep `specification.html`, `analysys.html`, and `tasks.html` current locally through `.internal-docs/documents.py`. The internal documents and evidence are intentionally outside Git.
- Distinguish automated checks, native GUI observations, and performance measurements.
- Stop and reset computer use immediately once it is no longer needed.

## Automated quality checks

- Run `scripts/Test.ps1` for the shared automated pipeline: rustfmt check, strict Clippy, Rust tests and offline PowerShell/Python tool tests. Failures must block packaging and deployment, including `Build-Release.ps1 -SkipBuild`.
- Keep native GUI observations, optional ignored tests, security dependency audits and real performance measurements distinct from this offline pipeline. Do not claim those checks passed merely because the pipeline passed.

## Performance monitoring

- Before editing performance-sensitive code, freeze the last known-good executable and its dependencies and metadata; never overwrite the original baseline or silently replace it to hide a failure.
- Use the existing Measure-Startup Pilot and randomized Measure workflow on a quiet machine under matched conditions. Avoid surprise native viewer launches while the user is busy. Record renderer, fixture hashes, monitor and DPI, animations and cache regime; compare cold attempts and warm runs separately.
- Distinguish CPU-ready, GPU upload, and onscreen observation. Functional diagnostics are not performance measurements. Record unmeasured metrics as unmeasured, never as a performance pass.
- Compare complete paired reports with scripts/Compare-Performance.ps1; by default the result is written to .local/performance/latest-comparison.json. A matching report with regression, inconclusive, or incomparable status blocks release; no report for the current executable means performance is unmeasured, not passed. A known regression blocks release; investigate an inconclusive comparison. A statistical pass is not proof that no regression exists. Preserve the automatic release workflow above after relevant checks; documentation-only edits do not require code benchmarks.
- New measurement runs record the actual renderer and profile, monitor identity and per-window DPI, and animation state for both roles in metadata.comparison_context; missing or mismatched evidence makes a run incomparable. Existing reports are evidence and must not be retroactively supplemented with invented or unverified conditions. Older reports without these conditions are incomparable; no performance baseline is calibrated merely by functional GUI trials.

## Design contract (platí pro nové i upravované rozhraní)

Podrobná zadání a změny rozhodnutí jsou v místní složce `.internal-docs/`, v souborech `specification.html`, `ux-proposal.html` a `analysys.html`. Tento kontrakt je závazný souhrn společných pravidel; nová komponenta je musí použít i bez opakované připomínky uživatele. Novější výslovné zadání uživatele má přednost před historickou maketou.

### Společný vizuální jazyk

- Používejte existující paletu `theme`, sdílené widgety, ikony a typografii. Výchozí neostylovaný egui formulář není hotový návrh. Nezavádějte pro novou funkci jiné checkboxy, křížky, tlačítka nebo povrchy.
- Respektujte tmavé/světlé téma, výchozí/systémovou/vlastní paletu, velikost písma, zoom UI a Windows DPI. Rozměry udávejte v logických bodech; neobcházejte měřítko pevnými fyzickými pixely.
- Běžné i vysvětlující texty mají stejný čitelný základ (výchozí 14 bodů, respektovat uživatelskou velikost). Vysvětlení odlišujte sekundární barvou, nikoli nečitelným drobným písmem. Nadpisy mají jasnou hierarchii.
- Stejné prvky mají stejné rozměry, padding a mezery. Obsah řádku vertikálně centrujte podle skutečných obdélníků textu a ovládání. Pravé i levé okraje karet, polí a oddělovačů zarovnejte. Pozadí nesmí zbytečně přesahovat obsah ani obsah přetékat přes pozadí.
- Vysvětlení checkboxu odsaďte na začátek jeho textového popisku, ne na začátek checkboxu. Checkboxy mají všude jednotnou velikost, tmavší/odlišenou plochu a tlumený okraj; fajfka používá akcent tématu a nedotýká se okraje.
- Příbuzné akce seskupujte; oddělené skupiny mají skutečnou mezeru kolem oddělovače. Akce neduplikujte v několika současně viditelných panelech.
- Samostatná sousední tlačítka mají nejméně 8 logických bodů vodorovné mezery. Nulová mezera patří pouze dovnitř záměrně spojeného segmentového přepínače. Vnější rozdělení sloupců nesmí tuto nulovou mezeru zdědit do formulářů; skutečné response obdélníky ověřujte regresním UI testem při běžném i větším písmu a DPI.
- Vícesegmentové přepínače vypadají jako jeden celek s více stavy, nikoli několik nesouvisejících tlačítek. Taby mají zaoblené horní rohy, rovnou spodní hranu a akcentní podtržení/linku navazující na šířku panelu.

### Dialogy a dílčí panely

- Nové potvrzovací a vstupní dialogy používají společný styl a sdílené pomocné komponenty v `widgets`; stávající při úpravě sjednoťte. Výchozí vnitřní odsazení dialogu je 20 logických bodů, zaoblení 12. U kompaktních tooltipů a bublin používejte jejich vlastní sdílený styl, nikoli tento rozměr.
- Rozlišujte hlavičku, tělo a patičku. Nad tlačítky patičky VŽDY vede jemná vodorovná linka; kolem ní je svislá mezera (výchozí 12 bodů). Akční tlačítka patičky jsou VPRAVO, s jednotnou mezerou (výchozí 8 bodů). Výchozí vizuální pořadí je primární akce a poté Zrušit/Zavřít; zachovejte explicitně domluvené pořadí konkrétního dialogu.
- Hlavní akce je zřetelná; trvalé přepsání se výslovně pojmenuje a nikdy se neprovede samotným otevřením dialogu, změnou focusu nebo jeho zavřením. Křížek je společná ikona v pravém horním rohu, správně zarovnaná.
- Potvrzovací a vstupní plovoucí dialogy používají společné `widgets::dialog_header`, `dialog_frame` a `dialog_footer`, včetně odemčení, přejmenování a potvrzení. Dílčí panely nastavení, informací a prezentace se skleněným povrchem sdílejí záhlaví a tažení; zachovávají stabilní geometrii, scroll a navigační skupiny. Výchozí šedý titulek `egui::Window` nepoužívejte. Za záhlaví lze dialog táhnout myší, nikoli za obsah nebo tlačítko zavření. Ručně zvolenou polohu nepřepisujte výchozí kotvou každý snímek; při změně okna ponechte hlavičku a zavírání dosažitelné. Poloha je dočasná pro dané otevření, ne další trvalé nastavení.
- Escape zavírá nejvyšší aktivní vrstvu: nabídku/potvrzení, pak příslušný režim nebo panel a až nakonec aplikaci. Například potvrzení ořezu → ořez → prohlížeč. Textový focus nesmí Escape zablokovat. Jeden stisk nesmí zavřít více vrstev.
- Nastavení, informace a prezentace drží stabilní geometrii podle okna, nikoli podle délky zvolené sekce, názvu fotografie nebo počtu zdrojů. Ve standardním okně respektují horní UI/informační box a dolní pás se stejnými mezerami. Až v malém okně využijí více plochy až k použitelným okrajům; obsah pak svisle scrolluje. Patička zůstává dostupná.
- Otevření dílčího dialogu nesmí bez důvodu skrýt filmový pás nebo měnit aktivní složku/fotografii. Rozmazání patří jen pod skutečný obdélník dílčího panelu a při vypnuté průhlednosti se nepoužije. Nepřidávejte skokovou změnu rozmazaného pozadí toolbaru během přechodů.
- Vstupy mají stabilní šířku, vertikálně centrovaný text, viditelný focus a správný kurzor; nad ikonou vymazání je ukazatel, ne textový kurzor. Nabídnutý název se zaměří a Enter potvrdí. Dlouhé cesty zkracujte uprostřed podle skutečně naměřené šířky a zpřístupněte celé v tooltipu. Nikdy uživateli nezobrazujte technické prefixy `\\?\`/`\\?\UNC\`.

- Výjimka pro kompaktní kontextovou nápovědu ořezu: křížek je vlevo nahoře bez samostatného řádku. Šířku určuje nejdelší aktuální obsah, nikoli pevný rozměr. První řádek ponechá prostor křížku, další využijí celou šířku; texty i klávesové bubliny zůstávají zarovnané doprava.

- Validace formulářů patří přímo k odpovídajícímu poli nebo skupině polí: čitelný konkrétní text chyby a červený obrys neplatného vstupu. Globální stavový řádek není jediným místem chyby formuláře. Při úpravě hodnoty zastaralou chybu zrušte; změny existujících údajů se provedou až výslovným platným potvrzením.

### Myš, klávesnice a nabídky

- Každý ovládací prvek má rozlišitelný hover, aktivní stav, disabled stav a klávesnicový focus. Focus používá souvislý bílý obrys, který se neořezává a zůstává viditelný i ve světlém tématu; případný tmavý podklad obrysu zajistí kontrast. Hover a výběr nejsou totéž.
- Focus sám nespouští akci ani nepřepíná režim. Aktivace je Enter/mezerník/klik. F6 a Shift+F6 cyklují velké viditelné oblasti okna a obnovují jejich poslední platný focus; vynechávají skryté a deaktivované oblasti. Jde o konvenci Windows: https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions#f6-key . Tab a Shift+Tab procházejí jednotlivé samostatné ovladače formuláře. Grid fotografií, strom, toolbar a segmentový přepínač jsou složené komponenty s jediným tabulačním bodem; nikdy netabulujte přes všechny fotografie. Tab z textového vstupu vede na následující ovladač, nikoli na jinou velkou oblast. Šipky zachovávají stávající prostorovou navigaci na nejbližší prvek i přes hranice oblastí; ve vstupu zůstávají vodorovné šipky pro editaci. F6 nesmí spustit současně jiný příkaz ani uniknout z modálního dialogu.
- Bílý klávesnicový focus platí i pro hledání a všechna ostatní textová pole. Používejte společné `widgets::text_input`; zachovává nativní editaci, schránku a přístupnost. Červený obrys neplatného pole má přednost před bílým focusem. Výběr textu smí dál používat akcent palety.
- Mezery a typografii nastavujte centrálně přes egui `Style::spacing` a `TextStyle::{Body, Button, Heading}`. Nevytvářejte druhý seznam ekvivalentních fontů a základních mezer. Související ovladače používají `item_spacing`, rámy sdílený `window_margin`; větší skupinové a sekční mezery poskytují pomocné funkce v `ui_design`, odvozené jako násobky základní mezery. Sekundární text odlišujte barvou, ne menším písmem. Číselné rozměry ikon, obrazů a hran nejsou mezery a nemají se těmito hodnotami nahrazovat. Patička má primární akci vpravo a stav vlevo na témže řádku, nikdy další stavový text pod tlačítkem.
- Všechny nabídky používají společné ovládání: nahoru/dolů po položkách, Enter/mezerník aktivuje, Escape zavře, vlevo/vpravo zavře a přesune focus na sousední vhodný prvek. Klávesové zkratky v nabídkách jsou sekundární barvou a zarovnané vpravo.
- Tlačítko s viditelným textem neopakuje tentýž text v tooltipu: zobrazí pouze zkratku, případně skutečně doplňující vysvětlení. Ikonové tlačítko uvádí název akce i aktuální zkratku. Zkratky čtěte z konfigurace; nikdy je natvrdo nevypisujte v nápovědě.
- Nativní systémové dialogy používejte tam, kde dávají smysl (např. výběr složky). Standardní window controls mají jednotné chování Windows. Titulek s ikonou a názvem aplikace patří jen do režimu okna, ve fullscreenu se nezobrazuje.
- Horní lišta vybírá Aktivní složku / Oblíbené / Prezentaci; Galerie je samostatný zamačkávací přepínač. Následují Celá obrazovka, Nastavení a nabídka …. Stejné položky současně neopakujte nad filmovým pásem nebo v nabídce, když už jsou dostupné na liště. Operace s fotografií zůstávají pohromadě v dolním toolbaru; kontextová nabídka karty zachovává jejich pořadí a seskupení.
- Nabídka Otevřít v má ikony v jednom zarovnaném sloupci, pro chybějící ikonu jednotný fallback, naposledy použité aplikace na začátku a ostatní za oddělovačem. Nabízejte relevantní obsluhy konkrétního formátu; nerozdělujte aplikace na editory/prohlížeče bez spolehlivého podkladu.
- Běžné ovládání se spouští skryté. Dočasné vyvolání myší rozlišuje horní levou část pro toolbar, pravou pro informace a spodní oblast pro toolbar/pás. Trvalé zobrazení a automatické vyvolávání nejsou stejný stav. Nápověda prvního použití čte skutečnou zkratku z konfigurace a po pochopení se již nenabízí.

### Galerie, filmový pás a fotografie

- Galerie má stejná odsazení ve Složce, Oblíbených a Prezentaci. Hlavička je mimo scrollující grid, počet souborů je vpravo zarovnaný s kartami. Počet nemění polohu checkboxů. Čísla a data formátujte dle locale, včetně oddělení tisíců.
- Velikost náhledů měňte po celých počtech sloupců, aby vlevo i vpravo zůstalo stejné odsazení. Zobrazení názvů a poslední velikost náhledů se pamatují; hledání okamžitě filtruje a zvýrazní shody v názvech. Neztrácejte klávesnicový focus při přepnutí galerie/detailu.
- Hlavička a toolbar se přizpůsobují skutečné šířce obsahu: nejdříve schovat checkboxy do nabídky, podle potřeby sbalit hledání na lupu; v toolbaru nejdříve schovat popisky a ponechat ikony. Nabídka … zůstává dostupná. Další řádek nepřidávejte bez zadání. Cestu zkraťte až po využití prostoru a sbalení méně důležitého ovládání.
- Hledání, nabídka, výběr řazení a tlačítko směru řazení v hlavičce galerie mají jednotnou výšku i po sbalení. Kontrolujte skutečné rozměry ovladačů při běžném a větším písmu.
- Karty mají jemně zaoblené rohy. Zachovejte odlišení klávesnicového focusu, hoveru a právě otevřené fotografie. Tooltip reaguje také na myš, je vystředěný pod kartou, nad ní pouze při nedostatku místa; stejné okraje, maximálně tři řádky a znak ….
- V zamčeném stavu smí strom složek ukázat kořen chráněné větve se zámkem. Kořen nelze rozbalit a aktivace vyžádá odemčení. Galerie nadřazené složky ukáže dostupné fotografie. Stav „Soukromý obsah“ je uprostřed plochy v sekundární barvě, v Oblíbených jen po ověření, že jsou všechny uložené snímky zamčené.
- Oblíbenost na kartě indikuje žlutá hvězda, u ostatních se nabídne až při hoveru. Má kontrastní obrys a průhlednou/světlou výplň bez dodatečného kruhového pozadí. Přepnutí stavu je vidět ihned pod myší, barva i objevení/zánik mají krátkou animaci. Aktivní oblíbenost v toolbaru je také žlutá.
- Aktivní glow je jemný bílý přechod bez černé mezery u rámečku, rovnoměrně i v rozích, bez ostrého konce; nelineárně rychle slábne u okraje a pomalu doznívá. Rozzáří se až po ustálení focusu, na myš reaguje rychleji. Používá se shodně v gridu i pásu.
- Přepočet sloupců nesmí při otevření sidebaru přeskupovat fotografie: držte počet sloupců a měňte jejich rozměry. Sidebar patří jen do režimu Složka; jeho horní hrana lícuje s gridem, má jednotné taby s podtržením, společný pravý křížek a strom bez svislých čar. Koncové uzly bez podsložek nemají rozbalovací šipku.
- Postranní ouško nepřekrývají fotografie a reaguje jen na svůj prostor. Panel lze jeho tažením roztáhnout, stažením na nulu zavřít; při novém otevření použije výchozí šířku. Klávesnicí otevřený panel zaměří aktivní složku, Enter ji otevře a vrátí focus do gridu. Backspace v galerii přejde do nadřazené složky.
- Klávesnicový focus nesmí nutit grid vracet kolečko myši na starou pozici. Po ručním scrollu následující klávesová navigace vychází z viditelné oblasti. Home/End a Page Up/Down pracují se začátkem/koncem a stránkami, nikoli s jedním sloupcem. Při opuštění gridu se jeho klávesnicový rámeček nevydává za aktivní focus.
- Pás se pod myší samovolně neposouvá. Návrat k aktivní fotce má po opuštění prodlevu dvě sekundy, kterou návrat myši zruší. Při prvním otevření je už na správném místě. Rámeček a posun pásu jsou synchronní; krátký pás je vycentrovaný. Scrollbar je oddělený mezerou a zobrazuje se trvale, pouze pokud je kam scrollovat.
- U obrázků zachovejte poměr stran. Ořez náhledů nedeformuje: portrét drží horní část, krajina střed. Zobrazení mezi panely rezervuje místo jen pro trvale zapnuté UI; dočasné panely pod myší nesmějí způsobovat poskakování fotografie. Ruční zoom a posun mohou využít celou plochu.
- Informační bublina fotografie uvádí celou cestu pouze jednou; další řádek je datum pořízení (jinak změny) · rozlišení · pozice / celkem, zarovnaný vpravo. Opakované názvy a technické EXIF identifikátory do lidských popisků nepatří.
- Prezentace má jeden seznam zdrojů se zapnutím, celou zkrácenou cestou, pozicí, progress barem, váhou a řazením. Karty mají jednotné rozměry a padding, aktivní zdroj zřetelný boční pruh; nedostupný zdroj tlumený stav. Vedlejší akce patří pod …, spuštění má zřetelné tlačítko s play ikonou. Ručně/Automaticky je jeden přepínač; ruční režim deaktivuje interval. Dlouhý scan/míchání má lokální progress, ne černé nečinné rozhraní.
- Pozice zobrazujte lidsky od 1 (např. 1 / 100), ne od 0; rozlišujte pozici a zbývající položky. Technický popis plánovače nebo indexu nepřidávejte do běžného UI, pokud uživateli nepomáhá rozhodnout. Filmový pás i grid prezentace musí ukazovat skutečné pořadí přehrávání, nikoli jiné řazení zdrojové složky.
- Přesun fotografie nabízí psanou cestu, systémový výběr složky, Nedávné (výchozí tab) a Oblíbené složky. Taby mají podtržení, rychlé číslo je uvnitř cílového tlačítka před ikonou složky, odstranění nedávného cíle je samostatná ikona koše. Výška se mezi taby nemění; dlouhý seznam scrolluje. Po přesunu uživatel zůstává v původním albu. Kolize ukáže obě fotografie s rozlišením a datem a synchronním zoomem; nesmí potichu přepsat cíl.

### Animace, načítání a vizuální přejímka

- Animace mají rychlý rozjezd a tlumený dojezd, bez skoků, blikání, vracení staré fotky nebo nesynchronních vrstev. Fade-in i fade-out používejte symetricky. Volba animací rozhraní je nezávislá na přechodech fotografií.
- Tlačítka při běžném přechodu mezi fotkami zbytečně neblikají mezi enabled/disabled. Skutečně nepodporovanou akci (např. ořez animovaného GIF) zřetelně deaktivujte; neprezentujte nefunkční aktivní tlačítko.
- Fotografie má při startu prioritu před UI, skeny a dekoracemi. Zástupné obrázky ani text Načítání nesmějí jen problikávat; indikátor použijte se zpožděním pro skutečně delší práci. Prázdná uvítací obrazovka se neukazuje při probíhajícím načítání fotografie.
- Animované indikátory probíhajícího načítání jsou funkční zpětná vazba. Volba animací rozhraní vypíná přechody při změně stavu, indikátory načítání zůstávají aktivní.
- Přepnutí do galerie přes G, Backspace nebo tlačítko je okamžité i při probíhajícím načítání kolekce. Nezadržujte uživatele v detailu do dokončení skenu. Galerie ukáže aktuální kořen, skutečnou volbu podsložek a průběh načítání; nesmí ukázat staré fotografie jiné kolekce. Uložená rekurzivita se nesmí potichu měnit kvůli pomalému disku. Zavření čekající galerie zruší pouze požadavek na její otevření; pozdní výsledek ji sám znovu neotevře.
- Snackbar je samostatná čitelná vrstva, nezastavuje ovládání a neskrývá se spolu s UI; text a tlačítka jsou vertikálně centrované. Použijte jednotnou animaci a již existující komponentu zpětné vazby.
- Mazání/přesun vizuálně odhodí fotografii a odebere i její náhled; návazný výběr respektuje poslední směr procházení. Oblíbenost a play/pause používají jednotnou zřetelnou animovanou odezvu uprostřed. Ikony mají kontrast k fotografii, přednostně bílé a černé až na velmi světlém místě. Hranice/opakování seznamu musí být poznat i bez UI.
- Ořez používá stejné toolbarové pozadí a seskupení jako prohlížení, v okně je v title oblasti. Fotografií lze posouvat i pod UI. Rozeznatelný aktivní roh/hrana umožní šipky; nápověda je stručná, kontextová, vpravo a zavíratelná, s ikonami myši místo zkratek LMB/MMB. Defaultní uložení je nedestruktivní, trvalé přepsání má vlastní potvrzení.
- Před dokončením designové změny prohlédněte skutečné snímky Rust UI v tmavém i světlém tématu, běžné i malé velikosti a při vyšším DPI/zoomu. Ověřte focus, hover, scroll a dostupnost patičky. Nezvětšujte jen testovací okno, abyste schovali chybu v menším okně. Úspěšný build ani obdélníkové aserce nenahrazují pohled na skutečný výsledek.
- Offscreen snímky označujte jako offscreen, nativní přejímku a výkon vykazujte samostatně. Nezveřejňujte osobní cesty ani fotografie: používejte izolovaný profil a licencovanou demo sadu. Dočasné testovací servery a ovládání počítače po práci vypněte.
