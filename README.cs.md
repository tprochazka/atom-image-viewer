# ATomImageViewer

[English](README.md) · [Produktový web](https://www.atomsoft.cz/imageviewer/) · [Sestavení na GitHubu](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain)

Malý, rychlý a všestranný prohlížeč obrázků pro Windows, macOS a Linux od ATomSoftu, napsaný v Rustu. Procházejte složky v galerii, otvírejte fotografie na celé obrazovce nebo spusťte prezentaci z více složek.

![Galerie ATomImageVieweru s otevřeným stromem složek](web/assets/screenshots/folder-grid.webp)

## Funkce

- **Procházení a organizace.** Galerie, filmový pás, procházení složek a podsložek, filtrování podle názvu souboru, řazení podle cesty či data pořízení z EXIF a oblíbené fotografie i složky.
- **Prezentace.** Kombinujte snímky z více složek, nastavte jim váhu a pokračujte od uložených pozic. Přehrávání může být ruční nebo automatické.
- **Informace a úpravy.** Prohlížejte EXIF a informace o souboru, ořezávejte a otáčejte snímky v podporovaných formátech, přejmenovávejte, přesouvejte a mažte. Pokud v cíli už soubor existuje, můžete obě fotografie porovnat vedle sebe se synchronizovaným přiblížením.
- **Přizpůsobení.** Vyberte světlý nebo tmavý vzhled a barvu rozhraní, nastavte velikost písma a měřítko nebo si upravte klávesové zkratky. Rozhraní je v češtině a angličtině.
- **Soukromé složky.** Prohlížeč může chráněné složky skrýt za PIN a použít Windows Hello nebo Touch ID, pokud je dostupné. Ochrana platí uvnitř aplikace. Soubory nešifruje ani nemění jejich systémová oprávnění. [Soukromé složky na jednotlivých platformách](docs/privacy.md)

Podporované formáty zahrnují JPEG, PNG/APNG, GIF, WebP, BMP, TIFF a ICO. Možnosti úprav závisí na formátu.

## Začínáme

| Platforma | Požadavky a sestavení |
| --- | --- |
| Windows x64 | Windows 10 nebo 11. Aplikace využívá systémová rozhraní zavedená ve Windows 10 verze 1607. Nejstarší vydání Windows 10, na kterém funguje celá aplikace, zatím nebylo ověřeno. [Stáhnout beta verzi pro Windows](https://www.atomsoft.cz/imageviewer/#download). |
| macOS | macOS 15 je ověřený na Apple Silicon a Intelu. Starší verze zatím nebyly ověřeny. Nepodepsaný testovací balíček obsahuje aplikaci ve formátu `.app`. |
| Linux x64 | Balíček DEB je určený pro Ubuntu 24.04 LTS a vyžaduje glibc 2.39 nebo novější. Po rozbalení staženého artefaktu jej nainstalujte příkazem `sudo apt install ./ATomImageViewer-linux-amd64.deb`. |

Pro macOS a Linux otevřete úspěšný běh v [GitHub Actions](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain) a stáhněte artefakt pro svou platformu. GitHub vyžaduje pro stažení přihlášení. Ve Windows průvodce prvním spuštěním nabízí instalaci pro vlastní účet, pro všechny uživatele nebo přenosný režim. Na všech platformách můžete soubor otevřít z aplikace nebo do okna přetáhnout fotografii či složku.

| Výchozí zkratka | Akce |
| --- | --- |
| `G` | Přepnout galerii |
| `F4` nebo `Ctrl+B` | Přepnout panel složek v galerii |
| `I` | Zobrazit informace o fotografii |
| `H` | Zobrazit nebo skrýt ovládání |
| `F11` nebo `Alt+Enter` | Přepnout celou obrazovku |
| `F1` | Otevřít nápovědu ke klávesám |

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

## Licence

Zdrojový kód je pod licencí **GPL-3.0-or-later**. Podmínky a poděkování jsou v souborech [LICENSE](LICENSE) a [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Licence a autory jednotlivých ukázkových fotografií uvádí [seznam fotografií](web/data/photo-credits.md).

Technická podpora je dostupná na [support@atomsoft.cz](mailto:support@atomsoft.cz).
