# ATomImageViewer

[English](README.md) · [Produktový web a beta verze pro Windows](https://www.atomsoft.cz/imageviewer/)

Malý, rychlý a všestranný prohlížeč obrázků pro Windows od ATomSoftu, napsaný v Rustu. Procházejte složky v galerii, otvírejte fotografie na celé obrazovce nebo spusťte prezentaci z více složek.

![Galerie ATomImageVieweru s otevřeným stromem složek](web/assets/screenshots/folder-grid.webp)

## Funkce

- **Procházení a organizace.** Galerie, filmový pás, procházení složek a podsložek, filtrování podle názvu, řazení podle cesty či data pořízení z EXIF a oblíbené fotografie i složky.
- **Prezentace.** Kombinujte snímky z více složek, nastavte jim váhu a pokračujte od uložených pozic. Přehrávání může být ruční nebo automatické.
- **Informace a úpravy.** Prohlížejte EXIF a informace o souboru, ořezávejte a otáčejte snímky v podporovaných formátech, přejmenovávejte, přesouvejte a mažte. Pokud v cíli už soubor existuje, můžete obě fotografie porovnat vedle sebe se synchronizovaným přiblížením.
- **Přizpůsobení.** Vyberte světlý nebo tmavý vzhled a barvu rozhraní, nastavte velikost písma a měřítko nebo si upravte klávesové zkratky. Rozhraní je v češtině a angličtině.
- **Soukromé složky.** Prohlížeč může chráněné složky skrýt za PIN a použít Windows Hello, pokud je dostupné. Ochrana platí uvnitř aplikace. Soubory nešifruje ani nemění jejich systémová oprávnění.

Podporované formáty zahrnují JPEG, PNG/APNG, GIF, WebP, BMP, TIFF a ICO. Možnosti úprav závisí na formátu.

## Začínáme

Stáhněte si [beta verzi pro Windows x64](https://www.atomsoft.cz/imageviewer/#download). Při prvním spuštění si vyberte instalaci pro vlastní účet, pro všechny uživatele nebo přenosný režim. Obrázek otevřete z Průzkumníku nebo do okna přetáhněte obrázek či složku.

| Výchozí zkratka | Akce |
| --- | --- |
| `G` | Přepnout galerii |
| `F4` nebo `Ctrl+B` | Přepnout panel složek v galerii |
| `I` | Zobrazit informace o fotografii |
| `H` | Zobrazit nebo skrýt ovládání |
| `F11` nebo `Alt+Enter` | Přepnout celou obrazovku |
| `F1` | Otevřít nápovědu ke klávesám |

Tato větev sestavuje a testuje balíčky také pro Ubuntu 24.04 x64 a macOS 15 na Apple Silicon i Intelu. [Přehled portování](docs/multiplatform.md) odkazuje na ověřená sestavení a uvádí zbývající zkoušky na fyzickém hardwaru.

## Sestavení a testy

Ve Windows x64 nainstalujte Rust přes rustup a Visual Studio Build Tools se sadou **Vývoj desktopových aplikací pomocí C++**. Verzi nástrojů určuje [rust-toolchain.toml](rust-toolchain.toml) a verze závislostí [Cargo.lock](Cargo.lock). Společný testovací skript potřebuje také PowerShell a Python 3.

Z kořene repozitáře:

```powershell
cargo build --locked --release --bin ATomImageViewer
cargo run --locked --release --bin ATomImageViewer -- "C:\Fotky\ukazka.jpg"
.\scripts\Test.ps1
```

Testovací skript spouští rustfmt, přísnou kontrolu Clippy, testy v Rustu a offline testy nástrojů v PowerShellu a Pythonu. Distribuční ZIP pro Windows vytvoříte z čistého pracovního stromu příkazem `.\scripts\New-ReleasePackage.ps1 -Build`.

## Licence

Zdrojový kód je pod licencí **GPL-3.0-or-later**. Podmínky a poděkování jsou v souborech [LICENSE](LICENSE) a [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Licence a autory jednotlivých ukázkových fotografií uvádí [seznam fotografií](web/data/photo-credits.md).

Technická podpora je dostupná na [support@atomsoft.cz](mailto:support@atomsoft.cz).
