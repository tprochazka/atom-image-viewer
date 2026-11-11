# Původ kódu a licence

ATomImageViewer je poskytován pod GPL-3.0-or-later; úplný text je v LICENSE.
Copyright (c) 2026 ATomSoft. Program je poskytován bez záruky v rozsahu licence.
Volbu licence schválil vlastník projektu 11. listopadu 2026.

## Převzaté soubory

V této verzi nebyl přímo převzat zdrojový kód SimpleImageVieweru. Dosavadní
prohlížeč a základní přechody jsou samostatná implementace. SimpleImageViewer
(https://github.com/z16166/SimpleImageViewer, GPL-3.0-or-later) slouží jako
funkční a vizuální reference; jeho původní autorská oznámení mu zůstávají.

Při budoucím převzetí souboru nebo části kódu se zde uvede projekt, původní
soubor a commit, licence, původní autorské oznámení a datum/provedené úpravy.
Autorské a licenční hlavičky převzatého kódu se zachovají.

## Závislosti

Export výřezu JPEG používá jpeg-encoder 0.7.1, autor Volker Ströbel:
https://github.com/vstroebel/jpeg-encoder. Deklarovaná licence crate je
`(MIT OR Apache-2.0) AND IJG`; původní licenční texty jsou zachovány v
`docs/licenses/jpeg-encoder/`. Komprese je nové kódování s převzatými
kvantizačními tabulkami a vzorkováním, nikoli převzetí kódu jiného prohlížeče.
This software is based in part on the work of the Independent JPEG Group.

Knihovny určené Cargo.lock si zachovávají vlastní licence; licence projektu
jejich původní oznámení nenahrazuje. Microsoft Visual C++ runtime dodávaný
v balíčku je samostatná komponenta Microsoftu s vlastními podmínkami.

SOURCE.zip obsahuje verzované zdroje tohoto projektu a sestavovací skripty.
Závislosti a jejich přesné verze a kontrolní součty určuje Cargo.lock.
Tento lokální balíček nepředstavuje dokončený audit všech podmínek závislostí
pro externí distribuci.
