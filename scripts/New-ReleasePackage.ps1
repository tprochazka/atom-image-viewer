param(
    [switch]$Build,
    [switch]$LocalInstall,
    [switch]$AllowDirty,
    [ValidateRange(1, 64)][int]$Jobs = 1,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[1-9][0-9]*)?$')][string]$ReleaseVersion
)
$ErrorActionPreference = 'Stop'
if ($AllowDirty -and (!$LocalInstall -or $ReleaseVersion)) { throw '-AllowDirty is only for local development packages.' }
$projectRoot = Split-Path -Parent $PSScriptRoot
$identity = Get-Content -LiteralPath (Join-Path $projectRoot 'app-identity.json') -Raw -Encoding UTF8 | ConvertFrom-Json
Push-Location $projectRoot
try {
    & (Join-Path $PSScriptRoot 'Test.ps1') -Jobs $Jobs
    if ($Build) {
        $buildOptions = @{ Jobs = $Jobs; AllowDirty = $AllowDirty }
        if ($ReleaseVersion) { $buildOptions.ReleaseVersion = $ReleaseVersion }
        & (Join-Path $PSScriptRoot 'Build-ReleaseBinary.ps1') @buildOptions
    }
    $candidate = Join-Path $projectRoot (Join-Path 'target\release' $identity.executable_name)
    $proofFile = "$candidate.build.json"
    if (!(Test-Path -LiteralPath $proofFile -PathType Leaf)) { throw 'Candidate provenance is missing. Run a release build.' }
    $proof = Get-Content -LiteralPath $proofFile -Raw -Encoding UTF8 | ConvertFrom-Json
    $commit = (& git -C $projectRoot rev-parse HEAD | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $commit -notmatch '^[0-9a-fA-F]{40}$' -or $proof.commit -ne $commit) {
        throw 'Candidate was built from a different commit. Run a release build.'
    }
    if ($proof.PSObject.Properties['working_tree'] -and $proof.working_tree) {
        if (!$AllowDirty) { throw 'A working-tree build can only be packaged with -LocalInstall -AllowDirty.' }
        if ($proof.version -notlike '*-dev') { throw 'A working-tree build must use a development version.' }
        . (Join-Path $PSScriptRoot 'Get-WorkingTreeSnapshot.ps1')
        if ((Get-WorkingTreeSnapshot -Root $projectRoot -Revision $commit) -ne $proof.source_tree) {
            throw 'Working files changed after the build. Rebuild before packaging.'
        }
    } else {
        & git -C $projectRoot diff --quiet HEAD --
        if ($LASTEXITCODE -ne 0) { throw 'Tracked working tree changes differ from the packaged source.' }
    }
    if ($proof.exe_sha256 -ne (Get-FileHash -LiteralPath $candidate).Hash) { throw 'Candidate does not match its build provenance.' }
    if ($proof.version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(?:-dev|-beta\.[1-9][0-9]*)?$' -or (Get-Item -LiteralPath $candidate).VersionInfo.ProductVersion -ne $proof.version) {
        throw 'Candidate production version does not match its build provenance.'
    }
    if ($ReleaseVersion -and $proof.version -ne $ReleaseVersion) { throw 'Candidate version does not match the release tag.' }
    if ($proof.source_archive_sha256 -notmatch '^[0-9a-fA-F]{64}$') { throw 'Candidate lacks source archive provenance. Run a release build.' }
    & python (Join-Path $PSScriptRoot 'verify_static_crt.py') $candidate
    if ($LASTEXITCODE -ne 0) { throw 'Release executable failed static CRT import validation.' }
    $packageDir = Join-Path $projectRoot $(if ($LocalInstall) { 'dist\ATomImageViewer-local' } else { 'dist\ATomImageViewer' })
    New-Item -ItemType Directory -Path $packageDir -Force | Out-Null
    # Remove only this obsolete package-owned file, not installed dependencies.
    $obsoleteRuntime = Join-Path $packageDir 'vcruntime140.dll'
    if (Test-Path -LiteralPath $obsoleteRuntime -PathType Leaf) { Remove-Item -LiteralPath $obsoleteRuntime }
    Copy-Item -LiteralPath $candidate -Destination (Join-Path $packageDir $identity.executable_name)
    if ($proof.exe_sha256 -ne (Get-FileHash -LiteralPath (Join-Path $packageDir $identity.executable_name)).Hash) {
        throw 'Packaged candidate changed after provenance verification.'
    }
    Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE'), (Join-Path $projectRoot 'THIRD_PARTY_NOTICES.md') -Destination $packageDir
    $files = @($identity.executable_name, 'START.txt', 'LICENSE', 'THIRD_PARTY_NOTICES.md')
    if (!$LocalInstall) {
        $files += 'SOURCE.zip'
        & git -C $projectRoot archive --format=zip ('--output=' + (Join-Path $packageDir 'SOURCE.zip')) $commit
        if ($LASTEXITCODE -ne 0) { throw 'Source archive failed' }
        if ($proof.source_archive_sha256 -ne (Get-FileHash -LiteralPath (Join-Path $packageDir 'SOURCE.zip')).Hash) {
            throw 'Packaged source archive differs from the release build snapshot.'
        }
    }
    $instructions = @'
ATom Image Viewer {version} · ATomSoft — Windows x64

Spusťte ATomImageViewer.exe, otevřete fotografii nebo ji přetáhněte do okna.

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
C: nedestruktivní ořez JPEG/PNG; ukládá se do souboru obrázek.ext.atomviewer.json.
V ořezu: Alt vypne přichycení; šipky 1 px, Shift+šipky 10 px; alternativně Uložit kopii.
S: nastavení prezentace; mezerník: spustit / pozastavit prezentaci.
Ctrl+L: okamžitě zamknout soukromé složky; F1: nápověda.

Nastavení nabízí měřítko UI, animace, režim mazání, PIN a Windows Hello.
Jde o ochranu uvnitř aplikace, nikoli šifrování souborů. Hello vyžaduje Windows 11.

Registraci formátů proveďte v Nastavení aplikace. Výchozí aplikaci pak zvolíte
v Nastavení Windows. Po přesunu EXE registraci zopakujte.

Index .atomviewer-slideshow.sqlite je přímo v kořeni prezentace, pořadí se zachová.
Pozice je ukládaná lokálně. Nové soubory do indexu přidá výslovné přeskenování.

První verze: EXIF zápis jen JPEG; velké textury nad 8192 px jsou náhled.
Filmstrip a grid načítají náhledy až podle viditelné oblasti. Video je plánované.
Výchozí renderer je OpenGL; v Nastavení lze pro další start zvolit DirectX 12.

Licence aplikace: GPL-3.0-or-later (LICENSE). Původ kódu: THIRD_PARTY_NOTICES.md.
'@
    if (!$LocalInstall) { $instructions += "`nVerzované zdroje a sestavovací skripty této aplikace: SOURCE.zip." }
    $instructions.Replace('{version}', $proof.version) | Set-Content -LiteralPath (Join-Path $packageDir 'START.txt') -Encoding utf8
    $hashes = $files | ForEach-Object {
        $digest = Get-FileHash -LiteralPath (Join-Path $packageDir $_) -Algorithm SHA256
        "$($digest.Hash.ToLowerInvariant())  $_"
    }
    $hashes | Set-Content -LiteralPath (Join-Path $packageDir 'SHA256SUMS.txt') -Encoding ascii
    $proof | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $packageDir 'build-provenance.json') -Encoding UTF8
    if (!$LocalInstall) {
        $archiveFiles = ($files + 'SHA256SUMS.txt') | ForEach-Object { Join-Path $packageDir $_ }
        $archivePath = Join-Path $projectRoot 'dist\ATomImageViewer-win-x64.zip'
        Compress-Archive -LiteralPath $archiveFiles -DestinationPath $archivePath -Force
        Get-Item -LiteralPath $archivePath | Select-Object Name,Length
    }
} finally { Pop-Location }
