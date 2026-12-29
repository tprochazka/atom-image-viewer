# ATomImageViewer

[English](README.md) · [Produktový web](https://www.atomsoft.cz/imageviewer/) · [Ke stažení](https://github.com/tprochazka/atom-image-viewer/releases) · [Sestavení na GitHubu](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain)

Malý, rychlý a všestranný prohlížeč obrázků pro Windows, macOS a Linux od ATomSoftu, napsaný v Rustu. Procházejte složky v galerii, otvírejte fotografie na celé obrazovce nebo spusťte prezentaci z více složek.

![Galerie ATomImageVieweru s otevřeným stromem složek](web/assets/screenshots/folder-grid.webp)

## Funkce

- **Procházení a organizace.** Galerie, filmový pás, procházení složek a podsložek, filtrování podle názvu souboru, řazení podle cesty či data pořízení z EXIF a oblíbené fotografie i složky.
- **Prezentace.** Kombinujte snímky z více složek, nastavte jim váhu a pokračujte od uložených pozic. Přehrávání může být ruční nebo automatické.
- **Informace a úpravy.** Prohlížejte EXIF a informace o souboru, ořezávejte a otáčejte snímky v podporovaných formátech, přejmenovávejte, přesouvejte a mažte. Pokud v cíli už soubor existuje, můžete obě fotografie porovnat vedle sebe se synchronizovaným přiblížením.
- **Sdílení fotek ve Windows a macOS.** Tlačítko **Sdílet** v dolní liště otevře systémovou nabídku sdílení. U nedestruktivně oříznuté fotky akce **Sdílet originál** předá původní soubor.
- **Přizpůsobení.** Vyberte světlý nebo tmavý vzhled a barvu rozhraní, nastavte velikost písma a měřítko nebo si upravte klávesové zkratky. Rozhraní je v češtině a angličtině.
- **Volby při spuštění.** V části **Nastavení → Prohlížení** vyberte režim okna nebo celou obrazovku a určete, zda mají být panely vidět. Aplikace může obnovit poslední rozložení a volitelně si zapamatovat polohu a velikost okna i jeho maximalizaci.
- **Soukromé složky.** Prohlížeč může chráněné složky skrýt za PIN a použít Windows Hello nebo Touch ID, pokud je dostupné. Ochrana platí uvnitř aplikace. Soubory nešifruje ani nemění jejich systémová oprávnění. [Soukromé složky na jednotlivých platformách](docs/privacy.md)

Podporované formáty zahrnují JPEG, PNG/APNG, GIF, WebP, BMP, TIFF a ICO. V nabídce nástrojové lišty otevřete **Podporované formáty**, kde uvidíte dostupné vestavěné, systémové a doplňkové kodeky. Možnosti úprav závisí na formátu.

## Začínáme

| Platforma | Požadavky a sestavení |
| --- | --- |
| Windows x64 | Windows 10 nebo 11. Aplikace využívá systémová rozhraní zavedená ve Windows 10 verze 1607. Nejstarší vydání Windows 10, na kterém funguje celá aplikace, zatím nebylo ověřeno. Stažením a spuštěním EXE otevřete průvodce instalací. |
| macOS | macOS 15 je ověřený na Apple Silicon a Intelu. Starší verze zatím nebyly ověřeny. Rozbalte ZIP pro svůj procesor a přesuňte ATomImageViewer.app do složky Aplikace. Balíček má podpis ad hoc, pokud se při sestavení nepoužije Apple Developer ID a notarizace. |
| Linux x64 | Balíček DEB je určený pro Ubuntu 24.04 LTS a vyžaduje glibc 2.39 nebo novější. Stažený soubor nainstalujte příkazem `sudo apt install ./ATomImageViewer-linux-amd64.deb`. |

Veřejné balíčky vycházejí na [GitHub Releases](https://github.com/tprochazka/atom-image-viewer/releases). Po přihlášení na GitHub můžete stáhnout i testovací sestavení z úspěšného běhu v [GitHub Actions](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain). Ve Windows průvodce prvním spuštěním nabízí instalaci pro vlastní účet, pro všechny uživatele nebo přenosný režim. Na všech platformách můžete soubor otevřít z aplikace nebo do okna přetáhnout fotografii či složku.

| Výchozí zkratka | Akce |
| --- | --- |
| `G` | Přepnout galerii |
| `F4` nebo `Ctrl+B` | Přepnout panel složek v galerii |
| `I` | Zobrazit informace o fotografii |
| `H` | Zobrazit nebo skrýt ovládání |
| `F11` nebo `Alt+Enter` | Přepnout celou obrazovku |
| `F1` | Otevřít nápovědu ke klávesám |

## Volitelný renderer ve Windows

Ve Windows je v části **Nastavení → Výkon** volba **DirectX 11**. Automatika může vybrat DirectX 11 pro jediný hardwarový adaptér se starším ovladačem a nejvyšší úrovní Direct3D 11.0. Po změně režimu aplikaci restartujte. Průhledné panely v tomto režimu používají pozadí bez rozostření.

## Doplňkové kodeky

Doplňkové kodeky přidávají podporu formátů Targa, Netpbm, JPEG XL, JPEG XR, HEIC/HEIF, AVIF, statických SVG a JPEG 2000. Když fotka potřebuje některý z těchto kodeků, aplikace nabídne stažení balíčku a poté fotku znovu otevře. Pro ruční instalaci stáhněte ZIP s kodeky pro svou platformu ze stejného vydání na GitHubu jako prohlížeč a celou složku `codecs` rozbalte podle tabulky.

| Platforma | Archiv kodeků | Výsledné umístění složky `codecs` |
| --- | --- | --- |
| Windows x64 | `ATomImageViewer-codecs-win-x64.zip` | Vedle `ATomImageViewer.exe`. Pro běžnou instalaci pro jednoho uživatele použijte `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\codecs`. |
| Linux x64 | `ATomImageViewer-codecs-linux-amd64.zip` | `$XDG_DATA_HOME/atom-image-viewer/codecs`, nebo `~/.local/share/atom-image-viewer/codecs`, pokud proměnná `XDG_DATA_HOME` není nastavená. Pro systémovou instalaci z balíčku DEB použijte `/usr/lib/atom-image-viewer/codecs`. |
| macOS | `ATomImageViewer-codecs-macos-arm64.zip` (Apple Silicon) nebo `ATomImageViewer-codecs-macos-x64.zip` (Intel) | `~/Library/Application Support/ATomSoft/ImageViewer/codecs` mimo balíček `.app`. Cestu otevřete ve Finderu zkratkou `Cmd+Shift+G`. |

Prohlížeč vyhledá nové kodeky během procházení obrázků. Po výměně již načteného kodeku aplikaci restartujte. [Podrobnosti o kodecích a návod k sestavení](codecs/README.md)

## Sestavení a testy

Nainstalujte Rust přes rustup. Verzi nástrojů určuje [rust-toolchain.toml](rust-toolchain.toml) a verze závislostí [Cargo.lock](Cargo.lock).

- **Windows x64.** Nainstalujte Visual Studio Build Tools se sadou **Vývoj desktopových aplikací pomocí C++**. Testovací skript potřebuje také PowerShell a Python 3.
- **macOS.** Nainstalujte Xcode Command Line Tools.
- **Ubuntu 24.04 x64.** Nainstalujte překladač a další nástroje pro C, `pkg-config`, `libwayland-dev`, `libxkbcommon-dev` a `libglib2.0-dev`. Další balíčky pro systémové integrační testy uvádí [multiplatformní workflow](.github/workflows/multiplatform.yml).

Sestavení a testy spusťte z kořene repozitáře.

```sh
cargo build --locked --release --bin ATomImageViewer
cargo test --locked --all-targets
```

Ve Windows skript `./scripts/Test.ps1` navíc spouští rustfmt, přísnou kontrolu Clippy a offline testy PowerShellu a Pythonu. Distribuční ZIP pro Windows vytvoříte z čistého pracovního stromu příkazem `./scripts/New-ReleasePackage.ps1 -Build` v PowerShellu.

[Testovací nástroje](tests/tools/) zahrnují dvě integrační sondy pro macOS, které používá CI, a generátor syntetických dat pro test soukromých složek a prezentace. Cargo je spouští jako cíle typu example.

Odesláním tagu jako `0.1.46` spustíte řádné vydání, tag jako `0.1.46-beta.1` spustí předběžné vydání. [Release workflow](.github/workflows/release.yml) sestaví a ověří všechny platformy a zveřejní jejich balíčky společně. „O aplikaci“ zobrazuje celou verzi z tagu včetně přípony beta. Sestavení bez tagu použije vyšší z verze v Cargo.toml a další patch verze po nejvyšším tagu dosažitelném z daného commitu. Připojí příponu `-dev`.

## Technická dokumentace

- [Architektura aplikace](docs/architecture.md)
- [Formáty obrázků a dekódování](docs/image-codecs.md)
- [Konfigurace, soubory aplikace a obnova](docs/configuration.md)

## Licence

Zdrojový kód je pod licencí **GPL-3.0-or-later**. Podmínky a poděkování jsou v souborech [LICENSE](LICENSE) a [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Licence a autory jednotlivých ukázkových fotografií uvádí [seznam fotografií](web/data/photo-credits.md).

Technická podpora je dostupná na [support@atomsoft.cz](mailto:support@atomsoft.cz).
