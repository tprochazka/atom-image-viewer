param([switch]$Build, [string]$RuntimePath)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$identity = Get-Content -LiteralPath (Join-Path $projectRoot 'app-identity.json') -Raw -Encoding UTF8 | ConvertFrom-Json
Push-Location $projectRoot
try {
    if ($Build) {
        cargo build --release --locked --bin $identity.cargo_binary -j 1
        if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    }
    if (-not $RuntimePath) {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        $vsRoot = & $vswhere -latest -property installationPath
        $RuntimePath = Get-ChildItem -Path (Join-Path $vsRoot 'VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT\vcruntime140.dll') |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $RuntimePath -or -not (Test-Path -LiteralPath $RuntimePath)) { throw 'Pass -RuntimePath with the MSVC redistributable vcruntime140.dll path' }
    $packageDir = Join-Path $projectRoot 'dist\ATomImageViewer'
    New-Item -ItemType Directory -Path $packageDir -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path 'target\release' $identity.executable_name) -Destination (Join-Path $packageDir $identity.executable_name)
    Copy-Item -LiteralPath $RuntimePath -Destination (Join-Path $packageDir 'vcruntime140.dll')
    Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE'), (Join-Path $projectRoot 'THIRD_PARTY_NOTICES.md') -Destination $packageDir
    & git -C $projectRoot archive --format=zip ('--output=' + (Join-Path $packageDir 'SOURCE.zip')) HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Source archive failed' }
    @'
ATomImageViewer 0.1.0 · ATomSoft — Windows x64

Spusťte ATomImageViewer.exe, otevřete fotografii nebo ji přetáhněte do okna.
Ponechte vcruntime140.dll ve stejné složce (Microsoft Visual C++ runtime).

Ctrl+O: obrázek; Ctrl+Shift+O: složka; šipky: předchozí / další.
0: Fit; 1 (také numerická): 1:1; + / - nebo kolečko: zoom; tažení: posun.
F: oblíbená; F2: přejmenovat; M: přesun; R / Shift+R: JPEG EXIF otočení.
Delete: smazat; Zpět / Ctrl+Z: vrátit během 10 sekund; Ctrl+C: kopírovat obrázek.
Pokud Koš není dostupný (např. síť), upozornění a 30 s na vrácení před trvalým smazáním.
Během Undo lze dál prohlížet. Snackbar zůstává i při skrytém UI; fotka mizí i z náhledů.
Při běžném zavření se okno skryje a čekající smazání se hned dokončí na pracovním vlákně.
Proces skončí po dokončení mazání a údržby indexů; Zpět odeslané před zavřením má přednost.
Mazání a oblíbenost mají krátkou animaci; nastavení Omezení pohybu ji vypne.
Start se skrytým overlayem. H: zobrazit / skrýt UI; F11: fullscreen.
G: rozbalit / sbalit grid; Otevřít v nabídne další registrované aplikace.
C: nedestruktivní ořez JPEG/PNG; ukládá se do souboru obrázek.ext.atomimage.json.
V ořezu: Alt vypne přichycení; šipky 1 px, Shift+šipky 10 px; alternativně Uložit kopii.
S: nastavení prezentace; mezerník: spustit / pozastavit prezentaci.
Ctrl+L: okamžitě zamknout soukromé složky; F1: nápověda.

Nastavení nabízí měřítko UI, animace, režim mazání, PIN a Windows Hello.
Jde o ochranu uvnitř aplikace, nikoli šifrování souborů. Hello vyžaduje Windows 11.

Registraci formátů proveďte v Nastavení aplikace. Výchozí aplikaci pak zvolíte
v Nastavení Windows. Po přesunu EXE registraci zopakujte.

Index .lumenview.sqlite je přímo v kořeni prezentace, pořadí se zachová.
Pozice je ukládaná lokálně. Nové soubory do indexu přidá výslovné přeskenování.

První verze: EXIF zápis jen JPEG; velké textury nad 8192 px jsou náhled.
Filmstrip a grid načítají náhledy až podle viditelné oblasti. Video je plánované.
Výchozí renderer je OpenGL; v Nastavení lze pro další start zvolit DirectX 12.

Licence aplikace: GPL-3.0-or-later (LICENSE). Původ kódu: THIRD_PARTY_NOTICES.md.
Verzované zdroje a sestavovací skripty této aplikace: SOURCE.zip.
'@ | Set-Content -LiteralPath (Join-Path $packageDir 'START.txt') -Encoding utf8
    $hashes = $identity.executable_name,'vcruntime140.dll','START.txt','LICENSE','THIRD_PARTY_NOTICES.md','SOURCE.zip' | ForEach-Object {
        $digest = Get-FileHash -LiteralPath (Join-Path $packageDir $_) -Algorithm SHA256
        "$($digest.Hash.ToLowerInvariant())  $_"
    }
    $hashes | Set-Content -LiteralPath (Join-Path $packageDir 'SHA256SUMS.txt') -Encoding ascii
    Compress-Archive -LiteralPath $packageDir -DestinationPath (Join-Path $projectRoot 'dist\ATomImageViewer-win-x64.zip') -Force
    Get-Item -LiteralPath (Join-Path $projectRoot 'dist\ATomImageViewer-win-x64.zip') | Select-Object Name,Length
} finally { Pop-Location }
