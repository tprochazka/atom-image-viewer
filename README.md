# ATomImageViewer

Výrobce: **ATomSoft**. Dřívější vývojový název byl LumenView.

Malý desktopový prohlížeč fotografií pro Windows. Vlastní implementace v Rustu, inspirovaná výsledky průzkumu; kód cizích prohlížečů nebyl převzat.

- [Specifikace všech požadavků](specification.html)
- [Analýza, návrhy UI a výsledky měření](analysys.html)
- [Úkoly a stav ověření](tasks.html)

## Sestavení a spuštění

Aktuální stabilní Rust ověřený 10. 11. 2026: **1.99.1**. Toolchain je připnutý; závislosti aplikace uzamyká Cargo.lock. Windows x64, MSVC build tools. Nativní závislost SQLite se sestavuje automaticky; vcpkg ani univerzální video kodeky nejsou potřeba.

```powershell
cargo build --release --locked --bin ATomImageViewer
# Lokální distribuční ZIP ze zdrojů aktuálního commitu:
./scripts/package.ps1 -Build
cargo run --release --bin ATomImageViewer -- "C:\Fotky\obrazek.jpg"
cargo run --release --bin ATomImageViewer -- --slideshow "D:\Fotky"
```

`--slideshow` otevře slideshow; `S` spravuje její zdroje. Složky lze přidávat přes nativní Windows dialog, zapínat, vypínat, nastavit jim váhy nebo je odebrat. Plánování je deterministický vážený round-robin: 50/50 střídá zdroje A-B, poměr 2:1 dává dvě položky A na jednu B. Jde o férové kvóty, ne váženou náhodu. U každého rootu je zachováno již uložené pořadí položek. `Pokračovat` otevře recent root; jeho volba `Přeskenovat složku` znovu sestaví index. Režim Ručně / Automaticky a interval 0,5–60 s jsou samostatné; mezerník přehrávání pozastaví nebo obnoví.

Každý zdroj obnovuje vlastní poslední spotřebovaný index uložený lokálně atomicky. Zpětná historie obsahuje nejvýše 512 skutečně smíchaných položek a `Další` ji přehraje před spotřebou nových. Po restartu se zachovají kurzory rootů, ale nikoli historie ani kredity plánovače, takže se neobnovuje přesně poslední smíchaná relace. Recept a konkrétní smíchaný seznam pro opětovné otevření zůstávají budoucím úkolem. SQLite index `.atomviewer-slideshow.sqlite` zůstává v každém rootu; živé procházení používá streamované bodové dotazy a jednu SQLite connection na zdroj.

## Release instalace a asociace Windows

Distribuční sestavení čte zdroje z dočasného archivu vybraného Git commitu. Balíček ověří, že jeho `SOURCE.zip` má stejný SHA-256 jako archiv použitý při sestavení. Nástroje a uzamčené závislosti poskytuje místní sestavovací prostředí. Kontroly projektu běží v pracovním stromu.

Po úspěšném dokončení testování změn kódu se release vždy automaticky sestaví a nasadí přes `Build-Release.ps1`, bez další rutinní žádosti o potvrzení. Je-li třeba prohlížeč zavřít, zavře se běžně se zachováním nastavení. Po nasazení se ověří shoda instalovaného EXE se sestavením a balíčkem; skutečný blok instalace se výslovně oznámí. Samotná změna dokumentace nevyžaduje rebuild shodného programu. Trvalé pravidlo je v [AGENTS.md](AGENTS.md).

```powershell
./Build-Release.ps1
# Bez spuštění po instalaci; volitelně otevřít Windows Výchozí aplikace:
./Build-Release.ps1 -NoStart -OpenDefaultApps
```

Skript sestaví uzamčený release (standardně jeden build job), připraví balíček, ověří jeho kopii a registruje instalovaný EXE v `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe`. Při problému vrací předchozí instalaci; běžící instanci standardně neukončuje. `-StopRunning` ji výslovně povolí ukončit, `-Jobs` nastaví souběžnost a `-SkipBuild` použije existující release. Balíček je `dist/ATomImageViewer/ATomImageViewer.exe` a ZIP `ATomImageViewer-win-x64.zip`. Skript také vytvoří zástupce `%APPDATA%\Microsoft\Windows\Start Menu\Programs\ATomSoft\Atom Image Viewer.lnk` cíleného na instalovaný EXE. Mockované testy PowerShell 5.1 ověřily nasazení, cíl zástupce a rollback při chybě registrace. Release instalace 10. 11. 2026 prošla a skutečný zástupce se správným cílem otevřel okno instalované aplikace. Při přímém spuštění se zobrazil syntetický JPEG a šipka otevřela další obrázek. Podrobnosti uvádí [záznam vydání](benchmarks/atom-release-2026-11-10.json). Ruční volba výchozí aplikace zatím nebyla dokončena; všech 10 kontrolovaných asociací zůstalo po instalaci beze změny a žádná nebyla výchozí pro ATomImageViewer.

Po dokončení příslušných testů proveď release automaticky spuštěním `./Build-Release.ps1`; běžná release instalace nevyžaduje další potvrzení. Pokud aplikace běží, zavři ji řádně před nasazením; neukončuj ji násilně. Pokud instalaci něco blokuje, uveď release jako čekající na nasazení, nikoli jako nainstalovaný.

Identita v [app-identity.json](app-identity.json) odděluje zobrazovaný název od stabilních ID `ATomSoft.ATomImageViewer` a `ATomSoft.ATomImageViewer.Image`. Při změně zobrazovaného názvu se ID nemění; při změně složky nebo EXE je nutná migrace registrovaných příkazů a zachování starých ProgID jako aliasů pro existující volby. Staré `LumenView.Image` a `Applications/lumenview.exe` jsou směrovány na nový stabilní EXE; starý záznam RegisteredApplications se odstraní jen při potvrzeném vlastnictví. Registrace neupravuje ani nepočítá hash chráněného UserChoice. Výchozí aplikaci vybírá uživatel v [Nastavení Windows](https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-default-apps-settings); viz též [platforma výchozích aplikací](https://learn.microsoft.com/en-us/windows/apps/develop/launch/default-apps-platform).

Nastavení se ukládá do `%APPDATA%\ATomSoft\ImageViewer`; bezpečná migrace předchozí konfigurace LumenView zahrnuje oblíbené, soukromí a PIN i soubory pozice a zachovává zdroj. Migrace čeká na konečné ověření.

## Ovládání

První spuštění používá fullscreen. F11 přepíná celou obrazovku a okenní režim; poslední stav se ukládá a při dalším spuštění obnoví. Esc v aplikačním dialogu zavře celý prohlížeč a zachová zvolený režim; v nativním Windows výběru složky Esc pouze zruší picker. Uživatelské nastavení je v `%APPDATA%\ATomSoft\ImageViewer\config\settings.json`, položka `fullscreen` má hodnotu `true` nebo `false`. Starší JSON bez této položky používá fullscreen. Pořadí a pozice slideshow zůstávají oddělené od režimu okna.

Ctrl+O obrázek, Ctrl+Shift+O složka; šipky/Page Up/Down procházení, Home/End kraj seznamu. 0 Fit, 1 skutečné 1:1 (na českém rozložení lze použít numerický blok). Kolečko nebo klávesy + / − (včetně numerického bloku) zvětšují obrázek, tažení jej posouvá. F oblíbená, F2 přejmenování, M přesun, R/Shift+R otočení JPEG přes EXIF. Prohlížeč začíná se skrytým overlayem; H jej zobrazí/skryje. F11 fullscreen, S indexy slideshow, mezerník přehrávání, Ctrl+L okamžité zamčení, F1 nápověda. Tab/Shift+Tab a Enter ovládají prvky. Nastavení nabízí samostatný plynulý zoom UI nad systémovým DPI.

V Nastavení lze aplikaci zaregistrovat pro podporované obrazové formáty. Poté ji uživatel zvolí ve Výchozích aplikacích Windows nebo v Otevřít v programu. Registrace nepřepisuje chráněný UserChoice. EXE po registraci nepřesouvejte; po přesunu registraci zopakujte.

## Formáty a omezení první verze

JPEG, PNG/APNG, GIF, WebP, BMP, TIFF a ICO. EXIF orientace se uplatňuje při dekódování. Trvalé otočení bez rekomprese je zatím pouze pro JPEG: zápis mění EXIF a zachovává komprimovaný scan i datum změny. GIF/APNG/WebP se dekódují průběžně s nejvýše dvěma čekajícími snímky. Animované snímky mají limit 16 Mpx; u statických obrázků je limit dekodéru 384 MiB a textury nad 8192 px se zmenšují, takže jejich náhled není plnohodnotné 1:1.

Soukromý režim filtruje vlastní výběr obrazových souborů, historii, oblíbené, sken i načítání položek existujícího indexu. Po spuštění je zamčený; stav odemčení se neukládá. PIN je Argon2id hash s náhodnou solí. Windows Hello je implementováno pomocí desktop interop s HWND, ale skutečné systémové ověření vyžaduje podporované zařízení a nebylo automatizovaně potvrzeno. Výběr složek používá nativní Windows dialog, který může ukazovat názvy mimo vlastní filtrovaný seznam aplikace; po výběru aplikace zamítnutý root neskenuje ani z něj nenačte fotografie. Jde o ochranu uvnitř aplikace, nikoli šifrování nebo ochranu proti úpravě konfiguračních souborů uživatelem stejného účtu.

Filmstrip, grid, vážená náhodná volba, přenosný slideshow recept, přímé otevření uloženého smíchaného seznamu poklepáním a systémové video zůstávají dalšími úkoly. Vícezdrojové vážené round-robin je implementováno ve zdrojích, ale čeká na úplnou GUI přejímku; 4K, fyzická média ani NAS runtime nejsou tímto ověřené. Vše je evidováno v HTML.

## Animace a návrh UI

První fotografie se standardně objeví z černé s jemným přiblížením. Nastavení nabízí úvodní animaci, omezení pohybu a přechody Bez přechodu / Prolnutí / Prolnutí s přiblížením / Posunutí / Překrytí / Prolnutí přes černou, s délkou 100–1000 ms (výchozí 250 ms). Přechod nemění Fit/1:1; ruční zoom nebo posun jej ukončí. Slideshow počítá interval až po dokončení přechodu. Vykreslení drží nejvýše aktuální a jednu předchozí texturu, bez přepočítávání pixelů na CPU v každém snímku. Vizuální kvalita a plynulost v reálném okně jsou samostatná přejímka.

Interaktivní [UX návrh](ux-proposal.html) je návrh budoucího overlaye, nastavení a správy slideshow. Kompletní redesign není totožný s aktuálně implementovaným UI.

## Licence a původ kódu

Projekt používá GPL-3.0-or-later; viz [LICENSE](LICENSE) a [evidence původu](THIRD_PARTY_NOTICES.md). Přímé převzetí kódu SimpleImageVieweru je licenčně možné za splnění GPL, včetně zachování oznámení, označení úprav a odpovídajících zdrojových kódů při dalším šíření. V této verzi jeho zdrojové soubory přímo převzaté nejsou: členění nastavení a přechody slouží jako inspirace.

Balíček obsahuje LICENSE, THIRD_PARTY_NOTICES.md a SOURCE.zip s verzovanými zdroji projektu a sestavovacími skripty. Licence jednotlivých závislostí se tím nemění; před externí distribucí je nutné dokončit kontrolu jejich podmínek a odpovídajících zdrojů.

## Ověření a benchmarky

Společná lokální pipeline (bez spouštění GUI a skutečných výkonnostních měření):

```powershell
./scripts/Test.ps1
```

Spouští rustfmt, Clippy s chybou při varování, Rust testy a offline PowerShell/Python testy nástrojů. `Build-Release.ps1` ji povinně spouští před buildem a nasazením, také při `-SkipBuild`. Každá chyba zastaví další kroky. Rustfmt kontroluje formátování, soubory automaticky nepřepisuje. Clippy zahrnuje výchozí kontroly correctness, suspicious, style, complexity a perf; `-D warnings` zahrnuje také varování překladače o použití deprecated API, pokud nejsou v kódu výslovně potlačena. Nejde o bezpečnostní audit ani o měření skutečného výkonu. Ignorované GUI testy zůstávají samostatnou přejímkou.

Další vhodné nástroje: [cargo-audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit) pro známé bezpečnostní problémy závislostí, [cargo-deny](https://embarkstudios.github.io/cargo-deny/checks/index.html) také pro licence a povolené zdroje, [cargo-machete](https://github.com/bnjbvr/cargo-machete) pro nepoužívané přímé závislosti a [Miri](https://github.com/rust-lang/miri) pro vybrané testy paměťové bezpečnosti. Tyto dodatečné nástroje zatím nejsou součástí povinné pipeline. Miri nepokrývá běžné Windows GUI/FFI testy; pro parsery a dekodéry dává smysl samostatný [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html). Celou skupinu Clippy pedantic/restriction nezapínáme plošně; vhodná dodatečná pravidla se posuzují jednotlivě.

```powershell
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run --release --no-default-features --bin catalog-bench -- "D:\Fotky"
```

Kontrola zdrojů 10. 11. 2026: 20 Rust testů prošlo; Clippy s `-D warnings` a kontrola formátování také prošly.

Benchmark bez `--db` používá dočasnou lokální databázi a nemění fotografie. Historická měření LumenView v `benchmarks/` nebyla provedena s nově přejmenovaným EXE. Měření rozlišují databázi na lokálním disku a na NASu; nejde o obecný důkaz absolutně nejrychlejší možné implementace.

Vývojové GUI zkoušky používají vlastní syntetické soubory a oddělené nastavení přes `LUMENVIEW_CONFIG_DIR`. `examples/prepare_demo.rs` připravuje pouze takovou existující sadu. Diagnostické proměnné `LUMENVIEW_METRICS`, `LUMENVIEW_ANIMATION_METRICS` a `LUMENVIEW_ADAPTER_METRICS` jsou volitelné a v běžném provozu nevytvářejí logy ani telemetrii.

Původní rešerše v `analyza-prohlizecu.html` a složce `research/` zůstává na disku mimo verzovanou aplikaci. Build výstupy jsou v tomto prostředí přesměrované junctionem `target` na D:; nový checkout používá standardní Cargo target.


## Experimentální sestavení pro Linux a macOS

V Ubuntu ve WSL 2 nainstalujte projektový Rust toolchain přes rustup a balíčky
`build-essential pkg-config libglib2.0-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-0 libegl1 libgl1-mesa-dri mesa-vulkan-drivers`.
Z kořene projektu spusťte `cargo test --locked --all-targets` a pro zkoušku otevření
fotografie `cargo run --locked --bin ATomImageViewer -- /cesta/k/fotce.jpg`.
Při práci z `/mnt/c` lze přes `CARGO_TARGET_DIR` uložit build na linuxový disk.
WSLg otevře linuxovou aplikaci ve vlastním okně na ploše Windows.

Podrobný postup dalších úprav je v [plánu dokončení portu](docs/multiplatform.md).

GitHub Actions sestavuje Linux x86-64 a macOS Apple Silicon na jejich vlastních
runnerech. Linuxový DEB je určený pro Ubuntu 24.04 x64. macOS archiv obsahuje
`ATomImageViewer.app` s ad-hoc podpisem pro vývojovou přejímku. Po rozbalení
vyzkoušejte ve Finderu `Otevřít v` s běžící i ukončenou aplikací. Výchozí
asociace určuje uživatel v nastavení systému. Nativní okno, fullscreen, zoom
a otevření galerie ověřte v přihlášené grafické relaci.

Na macOS aplikace otevírá systémové dialogy AppKit. Na Linuxu používá
portál pracovní plochy nebo Zenity. Aplikace umí kopírovat obrázek do
schránky na obou systémech. Odložené mazání používá GIO nebo systémový
koš Foundation a umožňuje akci vrátit. Zapamatování odemčení mezi spuštěními používá Secret Service na Linuxu nebo Keychain na macOS. Když je systémové úložiště zamčené nebo nedostupné, aplikace požádá o PIN.
