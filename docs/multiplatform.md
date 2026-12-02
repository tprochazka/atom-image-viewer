# Dokončení verze pro Linux a macOS

Cílem je stejný prohlížeč, galerie a prezentace na všech systémech. Systémové služby se připojí v modulech podle cílové platformy. Windows zůstává referencí pro chování a bezpečnost souborových operací.

| Milník | Linux | macOS | Přejímka |
| --- | --- | --- | --- |
| 1. Instalace a otevření souboru | Balíček DEB pro Ubuntu 24.04 x64, ikona a `.desktop` s MIME typy. Volba výchozího prohlížeče v systému. | Balíček `.app`, deklarace podporovaných typů v `Info.plist` a otevření z Finderu za studena i v běžícím okně. Bez průvodce. | Nativní sestavení a kontrola balíčků v CI. Otevření souboru s mezerami a Unicode ve správci souborů. Zachovat stávající výchozí aplikaci. |
| 2. Dialogy a schránka | Systémové otevření složky a uložení přes portál tam, kde je dostupný. Kopie obrázku na X11 i Waylandu. | Panely AppKit pro otevření a uložení. Kopie obrázku přes NSPasteboard. | Potvrzení i zrušení dialogu, fokus po návratu, vložení obrázku do jiné aplikace, průhlednost PNG. |
| 3. Koš a souborové operace | Systémový koš podle FreeDesktop. Ověřit lokální disky, externí svazky a nedostupný koš. | Koš AppKit. Ověřit lokální i výměnné svazky. | Zapnout mazání až po zkoušce Undo, vícenásobného mazání, zavření a obnovy. Ověřit oprávnění a symlinky i při přesunu, přepisu a ořezu. |
| 4. Soukromí a ovládání | PIN, volitelné zapamatování odemčení přes Secret Service, pokud je k dispozici. Ověřit mediální klávesy, systémový motiv, DPI a navigaci. | PIN, Keychain pro zapamatování odemčení, volitelné odemykání přes Touch ID. Ověřit Command zkratky, mediální klávesy, trackpad a Retina. | Chráněná fotka se nesmí zobrazit ani jako náhled před odemčením. Ověřit vypršení relace, zamknutí, klávesnici a příslušné systémové dialogy. |
| 5. Distribuce a přejímka | Rozhodnout podporované distribuce podle testů. Ověřit Wayland i X11 na skutečné linuxové ploše. | Podepsání Developer ID, notarizace a distribuce aplikace. Ověřit čistý Apple Silicon Mac. Podporu Intel rozhodnout podle samostatného buildu a přejímky. | Ověřit čistou instalaci, aktualizaci a odebrání, asociace, přechody, soukromé složky a reálný výkon. Windows pipeline musí stále projít. |

WSLg je vhodný pro místní sestavení a zkoušku prohlížeče. Integrace s linuxovým správcem souborů, portálem a košem vyžaduje i přihlášenou linuxovou plochu. GitHub Actions sestaví a otestuje kód na macOS, interaktivní přejímku Finderu, grafiky a klávesnice provedeme v grafické relaci na Macu.

## Stav přejímky

- **Linux x86-64:** DEB prošel instalací, přeinstalací a odebráním na
  Ubuntu 24.04 v CI. Izolované X11 a Wayland ověřily nativní okno,
  dialogy, přetažení, schránku a mediální klávesy. Obnova po odpojení
  prošla i proti izolovaným serverům SMB a NFS. Zbývají běžné linuxové
  plochy, fyzické externí disky, skutečný NAS a měření výkonu na reálném GPU.
- **macOS Apple Silicon a Intel:** Nativní CI revize `1e47281`
  sestavilo a zabalilo samostatné aplikace pro obě architektury na
  macOS 15. Prošly zkoušky Launch Services, připojení a zrušení listů
  AppKit, obsahu schránky, systémového koše a dočasné Klíčenky.
  Tentýž běh ověřil balíček pro Linux, včetně nuceného OpenGL, Vulkanu
  a přechodu na OpenGL při chybějícím ovladači.
  [Výsledky CI](https://github.com/tprochazka/atom-image-viewer/actions/runs/46935562918).
  Po změnách pro SMB znovu prošly balíčky a běžné nativní kontroly všech
  tří cílů na revizi `b1691ed`.
  [Výsledky CI](https://github.com/tprochazka/atom-image-viewer/actions/runs/46969492316).
- **Přejímka na fyzickém Macu:** Zbývá Touch ID, systémové potvrzení
  asociací, mediální klávesy, trackpad a Retina. Ke zkoušce veřejného vydání
  na čistém Macu je navíc potřeba podpis Developer ID a notarizace.

Milník 1 zahájen ve větvi `feature/multiplatform`. První nativní sestavení aplikace a společné testy pro obě platformy prošly na revizi `b0aa349`.

Milník 2 přidává nativní dialogy pro obrázky, složky a uložení ořezu. Linux vybere portál nebo Zenity. macOS používá AppKit. Kopírování obrazových dat pro obě platformy zachová alfa kanál a používá existující kontrolu soukromí. macOS zároveň nabízí odkaz na originál u neupravené fotky. Na Linuxu lze neupravenou fotku vložit buď jako PNG, nebo jako odkaz na původní soubor ze stejné schránky. Upravený snímek nabízí pouze obrazová data. Testy ověřují obě varianty mezi oddělenými procesy na izolovaném X11 i Waylandu. V nativním Nautilu 42.6 v izolovaném Sway bez XWaylandu vytvořilo Ctrl+V přesnou kopii původního souboru s diakritikou. Po uložení nedestruktivního ořezu schránka obsahovala jen oříznuté PNG, Nautilus soubor nevložil a původní soubor měl stejné bajty.

Milník 3 zapojuje GIO na Linuxu a systémový koš Foundation na macOS do existujícího odloženého mazání. Na Linuxu se trvalý náhradní režim použije po výslovném výsledku, že koš není dostupný. Na macOS se aplikace předem dotáže na koš zdrojového svazku. Pokud systém výslovně potvrdí, že koš nepodporuje, začne 30sekundové odpočítávání s možností vrácení. Když se nepodpora zjistí až při přesunu do koše, původní soubor se nejprve obnoví a aplikace spustí nové odpočítávání. Při neurčité chybě nebo nedostatku práv aplikace k trvalému smazání nepřejde. Na izolovaném připojeném svazku tmpfs skutečný GIO odmítl koš. Test ověřil třicetisekundový odpočet od první kontroly i po pozdním odmítnutí, obnovu původních dat přes Undo a dokončení trvalého smazání. Fyzické externí disky a síťové svazky zůstávají k ověření.

Na Linuxu skutečné SSHFS přes izolovaný SFTP server přidělilo původní a
odložené cestě rozdílné inode. Pro síťový svazek kontrola při vrácení
nebo dokončení pracuje s otiskem obsahu souboru namísto inode. Zkouška
ověřila totožná data po vrácení a dokončení druhého smazání. Samostatný
test odmítl změněný obsah se stejnou délkou a časem změny.

Správce mazání při ukončení výslovně uvolní zámek žurnálu. Na Unixu
jinak může jeho duplikát přežít v pomocném procesu do okamžiku, kdy
spustí nový program. Regresní test s otevřeným duplikátem dříve vynechal
obnovu při dalším startu. Po opravě aktivní instanci dál chrání zámek
a po jejím ukončení se čekající fotografie ihned obnoví. Zkouška
v nativním okně KWin navíc ověřila, že souběžná instance ponechá
čekající smazání být, restart po simulovaném pádu obnoví přesné bajty
a běžné zavření dokončí další čekající smazání.

Čtení žurnálu přesunu uvolňuje zámek i při ponechání záznamu. Na Unixu
regresní test drží sdílený deskriptor otevřený a ověřuje, že jej další
spuštění obnovy může zpracovat. Dokončený přesun a jeho zálohy zůstávají
ve stejném stavu.

Přejmenování a přesun používají na Linuxu a macOS systémovou operaci,
která odmítne existující cíl. Pokud ji svazek neposkytuje, může stále
fungovat dosavadní varianta s pevným odkazem (například na SSHFS).
Na skutečném FAT svazku v dočasném obrazu disku Linux ověřil zachování
obou souborů při kolizi a poté přejmenování, odložené mazání, Zpět
a přesun přes GIO do systémového koše pod původním názvem.
Bez podpory pevných odkazů si aplikace před předáním koši uloží ověřenou
kopii. Na stejném svazku test simuloval chybu po odebrání původní cesty
a potvrdil obnovu stejných dat. Přejímka na fyzickém disku a na macOS
zůstává otevřená.

Po odpojení FAT nebo při výpadku síťového svazku nevyhodnotí aplikace
chybějící cesty jako dokončené smazání, pokud byl uložen otisk obsahu.
Ponechá záznam pro další spuštění. Tři oddělené procesy na Linuxu ověřily
odložení smazání na FAT i exFAT, zachování žurnálu při startu bez svazku
a obnovu stejných bajtů po připojení svazku s novým inode. FAT a exFAT
zůstávají při běžném načítání náhledů ve frontě pro místní disky.
Samostatně připojené místní svazky používají otisk také tehdy, když
zachovávají inode. Dva dočasné obrazy ext4 vynutily připojení stejného
svazku pod jiným číslem zařízení. Žurnál přežil start bez svazku a poté
se obnovila stejná data. Stejnou třífázovou zkoušku splnilo také připojení
SMB 3 přes skutečný server Samba v izolovaném síťovém prostoru.
Po opětovném připojení hlásil jiný čas změny a identifikátor souboru.
Silný otisk umožnil bezpečně obnovit shodná data. Na revizi `84e413a`
prošel v odděleném síťovém a přípojném prostoru WSL i nativní klient
CIFS. Přesun zachoval oba soubory při kolizi a Zpět obnovilo původní data.
Po odpojení zůstal záznam smazání uložený a po připojení se vrátila
bajtově shodná fotografie s jiným inode. Stejné tři fáze
prošly na skutečném NFSv4.1 s dočasným serverem NFS-Ganesha a jiným
identifikátorem zařízení po připojení. Fyzické výměnné disky a skutečný
NAS zůstávají otevřené.

Na Apple Silicon i Intelu revize `b1691ed` ověřila nativní klient
SMB 3.1.1 proti dočasnému serveru Samba. Přejmenování, přesun na volné
jméno, potvrzené přepsání a Zpět zachovaly data. Třífázová zkouška
odloženého smazání ověřila zachování žurnálu bez připojeného svazku a
návrat původních bajtů po jeho připojení. Server odmítal výhradní
přejmenování, proto aplikace použila ověřenou kopii s výhradním vytvořením
cíle. Zkouška používá fotografie s ustáleným časem změny. Pokud server
během operace ještě aktualizuje identitu právě zapisované fotografie,
aplikace zachová originál.
[Apple Silicon](https://github.com/tprochazka/atom-image-viewer/actions/runs/46969495789),
[Intel](https://github.com/tprochazka/atom-image-viewer/actions/runs/46969489281).

Přesun fotografie s nedestruktivním ořezem prošel na SMB 3, NFSv4.1,
FAT a exFAT. Zkouška přesouvala soubor s diakritikou uvnitř připojeného
svazku i z místního disku. Ověřila zachování obou fotografií při kolizi,
přepsání po potvrzení, alternativní jméno a Zpět. Ořez zůstal u správných
dat a po přesunu nezůstal původní soubor s úpravami na místě. SMB při
zavření zapisovacího úchytu může změnit hlášený čas, proto kopie fotografie
i souboru s ořezem nastaví a ověří čas až po zavření tohoto úchytu.
Pokud cílový svazek uloží čas s jinou přesností, kopie souboru s ořezem
použije identitu skutečně zapsané fotografie. Test potvrdil rozdílnou
přesnost času na SMB, FAT i exFAT. Zpět po potvrzeném přepsání obnovilo
oba původní soubory i oba původní záznamy o ořezu.

Na macOS připojený obraz exFAT ověřil na Apple Silicon i Intelu
přejmenování, přesun na volné jméno, potvrzené přepsání a obnovu obou
fotografií s ořezem. Svazek odmítá výhradní přejmenování. Aplikace jej
nahrazuje ověřenou kopií vytvořenou pod výhradně rezervovaným názvem.
Stejný svazek ověřil odložené mazání, vrácení a trvalé dokončení.
Simulovaný koš odebral původní cestu a následně ohlásil nepodporovanou
funkci. Fotografie se obnovila ze zálohy a zůstala dostupná pro Zpět
po dobu nového odpočtu. Skutečný systémový koš prošel samostatným
testem na standardním svazku runneru.
[Zkouška Apple Silicon](https://github.com/tprochazka/atom-image-viewer/actions/runs/46935562918/job/143656173217)
a [zkouška Intel](https://github.com/tprochazka/atom-image-viewer/actions/runs/46935562918/job/143656173118).

Nabídka Otevřít v vyhledává podle typu obrázku přes GIO na Linuxu a Launch Services na macOS. Při spuštění znovu ověří registraci vybrané aplikace a použije stejnou ochranu fotografií jako na Windows.

V izolovaném KWin zobrazila nabídka zaregistrované obsluhy PNG a vynechala
samotný prohlížeč i testovací textový editor registrovaný jen pro text.
Vybraná obsluha obdržela přesnou cestu včetně mezery a diakritiky a při
dalším otevření se přesunula na první místo mezi nedávnými. Krátká
nabídka se nyní otevře nad dolním tlačítkem a výškou odpovídá obsahu.
Chybějící ikonu vykreslí stejný obrys okna nezávislý na písmu.
Zobrazení obou řádků bylo ověřeno v tmavém motivu i ve světlém motivu
při 1024 × 640, písmu 18 a zvětšení rozhraní 125 %.

Zapamatované odemčení používá Secret Service na Linuxu a Keychain na macOS. Profil na disku uchovává jen náhodnou značku. Oprávnění platí pouze při shodě značky, profilu, pravidel soukromí a doby platnosti. Ruční zamknutí značku odstraní i se zamčeným systémovým úložištěm. Izolovaná zkouška v Linuxu ověřila uložení a obnovu, vypršení i zamítnutí při zamčeném systému Secret Service. Zkouška uložení, obnovy, zrušení a vypršení prošla také v odemčené dočasné Klíčence na runneru macOS. Ve veřejném CI prošla i systémová zkouška zamčené dočasné Klíčenky.

Na macOS lze pro soukromé složky zapnout Touch ID. Pokud senzor chybí nebo systémové ověření uživatel zruší, aplikace nabídne PIN. Zkouška s fyzickým senzorem zůstává otevřená.

V nainstalovaném Linux DEB revize `c55e5db` prošel celý postup
v izolovaném KWin na Waylandu s odemčenou výchozí klíčenkou Secret Service.
Při přímém otevření chráněné testovací fotografie ji zrušení dialogu ani
nesprávný PIN nezobrazily. Správný PIN otevřel fotografii a běžné zavření
uložilo 32bajtovou značku relace. Nové spuštění zobrazilo stejnou fotografii
bez PINu. Ruční zamknutí ji skrylo, odstranilo značku a další spuštění
opět vyžádalo PIN.

Na macOS aplikace přijímá Command pro běžné zkratky a zobrazuje ho jako Cmd. Na Linuxu i macOS reaguje na mediální klávesy, které systém předá aktivnímu oknu. Předávání fyzických kláves se ověří v grafické relaci na obou systémech. Přepínač měřítka má funkční alternativu V. Fyzická klávesa Num * už přepíná měřítko v izolované relaci X11 i Wayland. Na macOS používá stejný příjem přes adaptér egui-winit. V editoru zkratek na nativním Waylandu při měřítku kompozitoru 2× se
fyzický kód numerické hvězdičky zaznamenal jako Num *, uložil spolu s V
a fungoval po novém spuštění. Testovací snímek se přepnul z přizpůsobení
na 640 fyzických pixelů v režimu 1:1 a zpět. Běžná hvězdička rozměr
nezměnila.

Na macOS přijímá aplikace také systémové události mediálních tlačítek
AppKit v aktivním okně. Zkouška na Apple Silicon i Intelu poslala do fronty
skutečného testovacího okna syntetické události obyčejné hvězdičky a Num *.
Adaptér nahlásil jen Num *. Z událostí stisku, opakování a uvolnění každé
mediální klávesy dostal prohlížeč přes běžnou obsluhu právě jeden příkaz
Další, Předchozí nebo Přehrát/Pozastavit. Zbývá přejímka fyzické klávesnice
v běžné relaci macOS, včetně samotné akce přepnutí velikosti v prohlížeči.
[Výsledek zkoušky AppKit](https://github.com/tprochazka/atom-image-viewer/actions/runs/46945841811).

Při volbě Systém čte macOS primární jazyk přímo z Foundation, také při spuštění z Finderu. Čeština i slovenština zvolí češtinu a ostatní jazyky angličtinu. Datum souboru a EXIF používá v detailu formát jazyka aplikace. Testy na Linuxu ověřují obě jazykové varianty, půlnoc a přestupnou sekundu. Nativní test Foundation na Apple Silicon i Intelu potvrdil češtinu pro českou a slovenskou první preferenci a angličtinu pro německou první preferenci i s českým regionem a češtinou jako druhým jazykem. Test používá parametry jednotlivých procesů. Přepnutí jazyka z běžného uživatelského účtu ve Finderu zůstává k ověření. [Výsledek nativních testů](https://github.com/tprochazka/atom-image-viewer/actions/runs/46940708781).

Linux používá první jazyk z preferencí GLib. Slovenská preference
rozhraní tak zvolí češtinu i při německém regionálním nastavení.
Při samotném německém jazyku aplikace použije angličtinu. Nainstalovaný
DEB v KWin ověřil všechny tyto kombinace včetně českého „2 soubory“.
Zkouška také rozlišila datum souboru, které se převede do místního času,
a EXIF, který zachová místní čas zapsaný fotoaparátem. Pro stejný
časový údaj se v časovém pásmu Europe/Prague v létě zobrazilo datum
změny 15. 7. 2024 00:30:45 a EXIF datum pořízení 14. 7. 2024 22:30:45.

Systémový motiv a akcent používají na Linuxu portál nastavení plochy, pokud je dostupný. macOS čte vzhled okna a akcent AppKit. Při chybějících údajích zůstává bezpečná výchozí paleta. Čtení systémového akcentu navazuje na existujícího pracovníka, který se spouští až po prvním potřebném překreslení ovládání.

V izolovaném X11 použila sestavená aplikace skutečný portál GTK. Změna
preference plochy za běhu přepnula horní lištu ze světlé na tmavou a
zpět. Ručně zvolený tmavý režim zůstal aktivní i při světlém nastavení
portálu. Starší GTK portál neposkytoval akcent. Ten samostatná zkouška
ve stejném grafickém prostředí ověřila přes testovací službu portálu:
změnily se vykreslené barvy lišty, neplatná hodnota použila výchozí akcent
a ručně zvolená barva vydržela změny portálu.

Nainstalovaný DEB revize `9e5c53b` v čistém Ubuntu Base 24.04.5 převzal
ze skutečného portálu KDE 5.27.11 za běhu střídání schémat Breeze Light,
Breeze Dark a Breeze Light. Po načtení upraveného světlého schématu přes
`plasma-apply-colorscheme` portál změnil akcent RGB (61, 174, 233) na
(211, 43, 104). Obě hodnoty se shodovaly se skutečně vykresleným tlačítkem.
Samostatný příkaz pro změnu akcentu bez změny schématu v této izolované
relaci hodnotu portálu nezměnil. Úplná relace Plasma a nativní macOS
zůstávají otevřené v T371.

Nainstalovaný DEB revize `c55e5db` v GNOME Shell 46 s Mutterem 46.2
převzal z portálu GNOME změnu světlého motivu na tmavý za běhu. Obě
varianty potvrdily pixely horní lišty. GNOME běželo vnořeně pod Xvfb
v izolovaném Ubuntu 24.04, aplikace se připojila přímo přes Wayland.

Metadatové úlohy oblíbených a náhledy rozlišují místní a síťové
přípojné body. Linux používá mountinfo, macOS uložené údaje getfsstat.
Směrování se obejde bez dotazu do připojeného síťového svazku. U místních
cest čte symbolické odkazy po jednotlivých částech a na hranici síťového
svazku zastaví průchod. Výsledky nadřazených cest znovu používá v jedné
dávce. Pokud systém nehlásí síťový svazek, odkazy číst nemusí. V izolovaném
FUSE svazku místní náhled dorazil, zatímco čtení ze svazku stále čekalo.
Samostatná zkouška ve stejném prostředí ověřila, že se při čekání uložila
nová metadata místní oblíbené fotografie a zachovala se uložená metadata
nedostupné fotografie. Obě zkoušky spouští
`bash scripts/smoke-linux-network-route.sh` na Linuxu s FUSE 3 a povoleným
vytvořením izolovaného uživatelského a přípojného prostoru.

Obě zkoušky prošly také na skutečném svazku SSHFS s dočasným SFTP serverem
na místní smyčce v odděleném síťovém prostoru. Server pozdržel požadavek
na vzdálenou fotografii, zatímco se dokončil místní náhled a zápis metadat.
V nativním okně prohlížeče v izolovaném X11 zůstala při řazení Oblíbených
podle velikosti vzdálená karta bez obrázku, zatímco místní fotografie už
byla vykreslená. Po uvolnění požadavku se vykreslila i vzdálená fotka. Čtyři oblíbené přes
místní odkaz na SSHFS v předchozí verzi obsadily všechna vlákna určená pro
místní náhledy. Se stejnými čtyřmi odkazy opravená verze zobrazila místní
fotku během čekání. Nové směrování rozpoznává cíl odkazu i pro metadata
oblíbených. Fyzický NAS s SMB/NFS a macOS zůstávají otevřené v T386.

Stavy zdrojových indexů v panelu Prezentace používají stejné rozpoznání
místních a síťových svazků. Každá fronta má vlastní pracovníky. Indexy se
otevírají pouze pro čtení, takže stav lze získat i z připojení bez zápisu.
V izolovaném SSHFS se dvě síťová čtení zastavila na časované bráně SFTP.
Původní verze nevrátila stav místního indexu. Opravená jej vrátila ještě
před uvolněním brány a poté načetla počty z obou vzdálených indexů, včetně
jednoho přes místní symbolický odkaz. V běžícím okně z DEB v izolovaném
X11 bylo během čekání vidět 7 místních fotografií a upozornění na dva
chybějící počty. Po uvolnění SFTP se součet změnil na 12. Jde o funkční
zkoušky. Měření startu ani nativní přejímka macOS zatím neproběhly.

Nativní okno na X11 ověřilo také jazyk tlačítka v panelu. Anglické
popisky Start slideshow a Pause i české Spustit prezentaci a Pozastavit
se přepnuly při spuštění a pozastavení stejné prezentace.

Nedokončený přesun s přepsáním přes síťový svazek zůstává pro ruční
kontrolu stejně jako na Windows. Samostatná zkouška SSHFS ověřila, že
kontrola startovacího žurnálu zachová záznam směřující přes místní
symbolický odkaz a neodešle žádný požadavek na síťový cíl.

Limit cache náhledů se na Linuxu přizpůsobuje hodnotě MemAvailable a na macOS odhadu z volných a znovu uvolnitelných stránek souborů. Sběr běží v existujícím vlákně monitoru. Bez údaje o rozpočtu paměti GPU zůstává horní mez 256 MiB.

Ve skutečném okně Linuxu v izolovaném X11 pod WSL2 ukázal panel Výkon
60,4 GiB dostupných z 62,7 GiB a automatický limit 256 MiB. Po procházení
768 syntetických fotografií cache obsahovala 623 náhledů (52,0 MiB).
Podvržený vzorek omezený na testovací přípojný prostor snížil dostupnou
paměť na 0,5 GiB z 8 GiB. Běžící aplikace snížila limit na 32 MiB,
uvolnila 240 náhledů a fotografie ve viditelné části zůstaly vykreslené.
Po zvýšení vzorku na 6 GiB limit postupně vzrostl na 192 MiB. Tato
zkouška ověřuje reakci aplikace na vzorky, bez tlaku na paměť počítače.
Ověření na macOS zůstává otevřené v T372.

Otevření dokumentu z Finderu používá samostatnou událost Launch Services. winit dál obsluhuje start aplikace a její okno. Automatický test zpracuje nativní seznam souborů i samostatnou cestu s diakritikou; dvojklik ve Finderu zůstává součástí nativní přejímky.

## Rychlý náhled velkých JPEGů

Windows používá WIC pro zmenšené dekódování. Na Linuxu a macOS má tuto
cestu nově i velké sekvenční JPEG. Pilot na Linuxu porovnal stejný výstupní rozměr
z plného dekódování a ze zmenšeného dekódování. Pro dva syntetické sekvenční
JPEGy vyšly mediány 672 proti 292 ms a 368 proti 165 ms. U dvou progresivních
JPEGů kandidát překročil rozpočet paměti ještě před vytvořením náhledu.
Pilot měří dekódování v paměti a nevypovídá o čase startu nebo vykreslení.
Protokol je v [benchmarks](../benchmarks/linux-scaled-jpeg-pilot-2026-12-02.json).

Rychlá cesta rozhoduje po přečtení hlavičky a pokračuje ze stejného
otevřeného souboru, ještě před vytvořením obecného JPEG dekodéru.
Při odmítnutí kandidátem může plný dekodér použít už načtená data.
Progresivní a ostatní nepodporované varianty přejdou na plné dekódování.
Test ověřil osm orientací, použití plných pixelů při vysoké kvalitě
a zachování uloženého ořezu. V izolovaném X11 se vykreslil sekvenční i
progresivní 54Mpx JPEG. První použil rychlý náhled, druhý plné dekódování.
Měření času zobrazení a ověření na síti zůstává otevřené.

## Nativní funkční ověření Linuxu

Na revizi `26dd6d9` se v izolovaném Xvfb a v izolovaném Sway bez XWaylandu
spustilo skutečné binární okno prohlížeče s dočasným profilem a dvěma
syntetickými PNG. V obou relacích byl na obrazovce zjištěn správný první
snímek, klávesa doprava zobrazila druhý a Escape ukončil proces běžnou cestou.
Výsledek byl potvrzen pixely z výstupu a diagnostickou stopou procesu.
Použil se softwarový renderer Mesa Lavapipe pod WSL2. Jde o funkční zkoušku,
nikoli měření výkonu, přejímku fyzického displeje nebo ověření instalace DEB.

Automatická kontrola balíčku DEB spouští prohlížeč přes jeho distribuovaný
soubor .desktop na izolované obrazovce. V dočasném profilu porovnává
registrovaný výchozí prohlížeč a kontrolní součty nastavení při přeinstalaci
i odebrání. Balíček revize `9e5c53b` prošel stejným životním cyklem
také lokálně v izolovaném prostředí z oficiálního Ubuntu Base 24.04.5.
Instalaci provedlo APT, skutečné okno se otevřelo ze zástupce na X11,
přeinstalace a odebrání proběhly přes dpkg. Kontrolní součty profilu
a výchozí aplikace PNG zůstaly stejné.

Automatická kontrola balíčku macOS předá jeden dokument při startu a druhý
stejné běžící instanci přes Launch Services. Používá oddělený profil,
počítadlo zobrazených fotografií a diagnostickou stopu po ukončení.
Test žádá AppKit o běžné ukončení. Při ukončení z AppKit aplikace dokončí
zápisy i v případě, že se řízení nevrátí z nativní smyčky. Přejímka
dvouklikem ve Finderu a klávesou Cmd+Q zůstává samostatná.

Tentýž test lze spustit z Terminálu v přihlášené relaci na Macu.
Použijte rozbalený balíček pro architekturu daného Macu a nejprve
zavřete případnou běžící instanci. Test vytvoří čerstvý profil i oba
syntetické snímky v dočasné složce. Nedotkne se výchozích asociací.

```bash
bundle="/úplná/cesta/ATomImageViewer.app"
scratch="$(mktemp -d)"
codesign --verify --strict "$bundle" &&
  swiftc -parse-as-library scripts/smoke_macos_bundle.swift -o "$scratch/smoke" &&
  "$scratch/smoke" "$bundle" "$scratch"
```

Na revizi `21f02fa` výběr obrázku v izolovaném Xvfb se Zenity ponechal
po opakované zkratce otevřený jediný výběr. Zrušení zachovalo první fotografii
a potvrzení druhé cesty ji zobrazilo. Skript pro balíček navíc zkouší X11
mediální klávesy. Další zkouška v izolovaném Sway bez XWaylandu použila
virtuální vstup zařízení se skutečnými evdev kódy pro další, předchozí a
přehrát/pozastavit. Obsluha změnila zobrazené fotografie v obou směrech,
přehrávání spustila a zastavila a prohlížeč mimo focus nereagoval.
Samostatné vodorovné kroky kolečka vyvolané nad velkou fotografií
navigovaly dopředu i zpět. Zbývá ověřit předávání systémových kláves
na běžné ploše a na macOS.

U vodorovného gesta na macOS nese každá událost z AppKitu údaj
o setrvačnosti. Po uvolnění trackpadu proto doběh nevyvolá další posun
fotky ani po vypršení krátké prodlevy. Test navigace ověřuje také to,
že setrvačnost nedokončí příliš krátké gesto. V nativním okně na
Apple Silicon i Intelu prošla série přímého posunu, doběhu a opačného
přímého posunu zadaná bez čekání mezi událostmi. Fyzický trackpad zůstává
k ověření. [Výsledek CI](https://github.com/tprochazka/atom-image-viewer/actions/runs/46948614866).

V Sway původní sestavení ztratilo oddělené klávesy Play a Pause při
převodu z winit do egui. Adaptér je nyní předává do společné obsluhy
přehrávání a podle fyzického kódu rozpozná také kombinované tlačítko,
které XKB může hlásit jako Play. Zkouška z nainstalovaného DEB v Sway
potvrdila spuštění a zastavení časovače samostatnými klávesami.
Nainstalovaný DEB prošel také zkouškou kombinované klávesy na X11. V KWin
potvrdila vstupní diagnostika dva příkazy z kombinované klávesy a výstup
potvrdil přehrání i zastavení. V témže okně prošly také Next, Previous
a oba směry vodorovného kolečka. Předávání fyzických kláves v plné
relaci Plasma zůstává k ověření.

Při ukončení linuxový prohlížeč zavře i vlastní výběr souboru nebo složky.
Pokud se prohlížeč ukončí bez úklidu, pomocný proces zareaguje na ztrátu
spojení. V Xvfb se skutečným Zenity prošlo normální zavření okna, simulovaný
pád prohlížeče, potvrzení jiné fotografie i zrušení. Samostatný pokus s
reálným portálem XDG a backendem GTK na soukromé sběrnici a displeji Xvfb
potvrdil, že se při zavření prohlížeče zavře také okno portálu. Oba procesy
portálu zůstaly funkční. Stejný skutečný backend v izolovaném Sway bez
XWaylandu ověřil zrušení v režimu okna a úklid při ukončení prohlížeče.
Automatizované kontroly používají normální požadavek správce oken na zavření.

Portál nyní dostává identifikátor okna prohlížeče. Wayland používá export
xdg-foreign, X11 identifikátor XID. Identifikátor zůstává platný po dobu
výběru. Bez dostupného portálu se použije dosavadní záloha Zenity.
Izolovaný Sway ověřil viditelnost dialogu nad fullscreenem, focus po
kliknutí, načtení druhé fotografie po potvrzení, zrušení a úklid při
zavření prohlížeče. Prohlížeč při výběru zůstal ve fullscreenu.
Samostatná zkouška v témže prostředí potvrdila také výběr složky a otevření
její fotografie, a pak uložení oříznuté kopie. Výsledný PNG měl 639 × 479 px,
původní PNG měl 640 × 480 px a jeho obsah se nezměnil.
Automatické převzetí focusu řídí kompozitor.

Zkouška s nainstalovaným DEB revize `9e5c53b` prošla také na čistém
Ubuntu Base 24.04.5 v izolovaném Sway bez XWaylandu. Systémový portál GTK
získal focus po kliknutí nad fullscreenem. Zrušení ponechalo původní
fotografii, potvrzení otevřelo jiný soubor a výběr složky vykreslil její
testovací fotografii, potvrzenou pixely výstupu. Zavření prohlížeče
ukončilo vlastní výběr a pomocný proces. Oba procesy portálu zůstaly
funkční.
Po otevření složky bylo možné hned použít Ctrl+C v detailu. Nezávislý
klient Waylandu přečetl PNG o rozměru 640 × 480 a přesné URI souboru
s mezerou a diakritikou v názvu.

Tentýž DEB prošel také v KWin 5.27.11 se skutečným portálem KDE 5.27.11.
KWin byl vnořený do izolovaného Xvfb a prohlížeč i dialog se připojily
přímo přes Wayland bez XWaylandu. Pixely výstupu potvrdily viditelný
dialog nad fullscreenem, zachování snímku po Escape i správnou fotografii
po výběru souboru a potom složky. Klávesnice fungovala hned po otevření
dialogu. Zkouška běžela bez úplné relace Plasma.

V téže izolované instalaci ověřila nativní relace GNOME Shell 46
s vypnutým XWaylandem také otevření systémového dialogu nad fullscreenem,
zachování původního snímku po Escape, výběr jiného snímku a výběr složky
s mezerami v názvu. Otevření správné fotografie ověřily pixely okna.
Dialog pro uložení oříznuté kopie prošel ve stejné relaci. Zrušení
nevytvořilo kopii, potvrzení uložilo PNG 639 × 480 px a zdrojové
PNG 640 × 480 px zůstalo bajtově shodné.

Na macOS jsou výběr fotografie, složky a cíle ořezu systémové panely AppKit.
Je-li nativní okno dostupné, mají podobu listu připojeného k danému oknu.
Panel se vytvoří na hlavním vlákně a jeho výsledek převezme pracovní vlákno.
CI na macOS potvrdilo připojení všech tří listů ke skutečnému AppKit oknu
a návrat po zrušení. Ruční zkouška focusu a výběru na ploše zůstává otevřená.

CI na macOS zkouší také čtení schránky ze samostatného procesu přes AppKit.
Používá unikátní pojmenovanou schránku se syntetickým PNG. Ověřuje alfa
kanál, odkaz na originální soubor s diakritikou, chybějící odkaz po úpravě
a zachování obsahu při odmítnutí kopie soukromé fotografie.

Kontrola schránky i následující kontrola koše prošly v CI na macOS.
Samostatná kontrola systémového koše vytvoří dva syntetické soubory.
Oba čekají na potvrzení smazání; první se obnoví přes Undo, druhý se
při běžném ukončení pracovníka přesune do systémového koše. Skript ověří
obsah souboru v koši a uklidí pouze tento vytvořený soubor.

## Distribuční podpis macOS

Interní CI používá zkušební podpis. Pro veřejný ZIP použijte na Macu
certifikát Developer ID Application a profil `notarytool` uložený v Klíčence:

```sh
python3 scripts/package_platform.py macOS target/release/ATomImageViewer ATomImageViewer-macos.zip \
  --developer-id 'Developer ID Application: ATomSoft' --notary-profile atomviewer
```

Identitu nahraďte přesným názvem nebo otiskem certifikátu. Skript podpis
ověří, vyčká na schválení od Applu, připojí potvrzení k aplikaci a po rozbalení
výsledného ZIPu znovu provede kontrolu podpisu, potvrzení a Gatekeeperu.
Přístupové údaje zůstávají v Klíčence. Žádné skutečné odeslání zatím neproběhlo.

## Diagnostické protokoly

V nastavení Soubory otevře tlačítko složku protokolů přes GIO na Linuxu
a přes NSWorkspace na macOS. Otevření běží na pracovním vlákně.
Linuxové CI ověřilo, že výchozí správce složek dostane přesnou cestu
k adresáři protokolů, i když cesta k profilu obsahuje mezery.
[Výsledek Linux CI](https://github.com/tprochazka/atom-image-viewer/actions/runs/46934125448/job/143650959112).

## Výběr grafického rozhraní

Linux v nastavení nabízí automatický výběr, Vulkan a OpenGL. Změna se
použije po restartu. Jestliže výslovně zvolené rozhraní při startu
selže před vytvořením prohlížeče, aplikace jednou zkusí automatický
výběr. Původní volba zůstane uložená a panel Výkon ukáže skutečně
použité rozhraní. macOS používá Metal.

## Výchozí aplikace pro fotografie

Instalace pouze zaregistruje podporované formáty. Výchozí aplikaci lze změnit
výslovným kliknutím v sekci Soubory. Linux používá GIO a nainstalovaný soubor
.desktop. Na macOS používá zabalená aplikace NSWorkspace. Systém může požádat
o potvrzení jednotlivých formátů. Po odmítnutí se další potvrzení nevyvolávají.

V čistém Ubuntu Base 24.04.5 byl DEB revize `9e5c53b` spuštěn v
izolovaném Sway. Samotné spuštění a otevření nastavení ponechaly všech
osm výchozích asociací beze změny. Až po kliknutí v sekci Soubory
potvrdilo rozhraní výsledek a GIO v nezávislém procesu vrátilo novou
výchozí aplikaci u všech osmi typů včetně aliasu ICO. Po zavření
prohlížeče otevřelo `gio open` PNG s mezerami a diakritikou v novém
okně nainstalované aplikace. Správný snímek potvrdily pixely výstupu.

## Přetažení fotografie nebo složky

Nativní kontrola v Sway bez XWaylandu odhalila chybějící příjem
přetažení ve winit 0.30.13. GTK zdroj zahájil přetažení `text/uri-list`
na sestavený prohlížeč. Prohlížeč nevyžádal data a GTK hlásilo chybu.
Příjem souborů na Waylandu je součástí [nového API winit 0.31](https://github.com/rust-windowing/winit/pull/4571).
[Přenesení do upstream řady 0.30](https://github.com/rust-windowing/winit/issues/4810)
správci neplánují. Příjem dokončeného tahu používá stávající Wayland
zařízení schránky v egui a omezuje velikost i dobu čtení dat. Aplikaci předává pouze
místní cesty po dokončeném přetažení, takže zůstávají v platnosti stávající
kontroly soukromí a režimu prohlížeče.

V izolovaném Sway opravená aplikace zobrazila přetažený obrázek i obsah
složky s diakritikou. Při zrušení tahu nebo nepodporovaném formátu si data
nevyžádala. Zamčený obrázek se nezobrazil. Po přetažení souboru ověřil
nezávislý klient PNG i přesný URI původního souboru zkopírovaného Ctrl+C.
Na čistém Ubuntu Base 24.04.5 přenesl také nativní Dolphin 23.08.5
fotografii i složku s mezerami a diakritikou do nainstalovaného DEB
revize `9e5c53b` v KWin 5.27.11 bez XWaylandu. Fotografie se otevřela
v detailu. Složka otevřela galerii s náhledem a kliknutí zobrazilo
správnou fotografii v detailu. Zkouška ověřila pixely výstupu v každém
kroku. Přejímka na běžné ploše zůstává otevřená.

V opačném směru Ctrl+C v detailu a Ctrl+V v Dolphinu vytvořily v jiné
složce bajtově shodnou kopii neupravené fotografie s diakritikou.
U fotografie s uloženým nedestruktivním ořezem nezávislý klient přečetl
jen obrazová data PNG o rozměru 410 × 480. Schránka nenabídla odkaz na
originál, Dolphin další soubor nevytvořil a originál zůstal shodný.

Vnořené GNOME Shell 46 s Mutterem 46.2 a bez XWaylandu odhalilo
nekompatibilitu s Nautilem 46.4. Nautilus při tahu nabídl mimo jiné
`text/uri-list`. Protokolové hlášení potvrdilo, že nabídku a vstup do
okna dostal objekt schránky egui na stejném Wayland spojení. Objekt
winit pro příjem přetažení tuto událost nedostal. Po sjednocení zařízení
pro schránku a tah v nainstalovaném DEB přešel prohlížeč na přetaženou
fotografii s diakritikou. Přetažená složka otevřela galerii a vykreslila
očekávaný náhled.

Souborovou schránku PNG a URI nyní publikuje stejné zařízení Waylandu.
Nezávislý klient v GNOME přečetl PNG o rozměru 640 × 480 a přesné URI
originálu. Nautilus 46.4 při Ctrl+V upřednostňuje obrazová data a vytvořil
nový PNG se správným rozměrem i barvou. Stejný DEB v KWin ověřil přetažení,
bajtově shodnou kopii souboru v Dolphinu a pouze PNG 410 × 480 u
nedestruktivně oříznutého snímku. Originál oříznutého snímku zůstal shodný.
V Sway stejný DEB po výběru složky systémovým dialogem znovu poskytl
nezávislému procesu PNG i přesné URI zobrazené fotografie.
V GNOME kliknutí na cestu fotografie po kopírování obrázku vložilo do
schránky přesný text s diakritikou. Samostatný proces pak dodal text,
který šel v dialogu přejmenování vložit a znovu zkopírovat. Escape
ponechal zdrojový soubor. Tento průchod textové schránky spolu s PNG
a URI z detailu ověřuje také `scripts/smoke_wayland_portal.py` v Sway.
Stejná zkouška v linuxovém CI přesune fotku s diakritikou z
nezávislého okna GTK do prohlížeče pomocí virtuálního ukazatele.
Kontroluje, že aplikace otevřela přesnou cestu a že zdrojový soubor zůstal
na místě. WayVNC slouží pouze jako vstup testu přes soukromý unixový socket.
