# Soukromé složky

Chráněné složky aplikace při zamčení nezobrazuje ani neotevírá. Odemčení platí jen pro aktuální běh aplikace; po novém spuštění jsou opět zamčené. Nastavení obsahuje cesty a hash PINu Argon2id s náhodnou solí, nikoli PIN v otevřeném textu. PIN musí mít 6 až 128 číslic. Při zamčení se nezobrazují ani názvy chráněných složek v historii a dalších nabídkách.

Jde o ochranu zobrazení v této aplikaci, nikoli o šifrování či omezení přístupu jiných aplikací a uživatelů systému. Nastavení a katalog mohou obsahovat cesty k souborům; pro ochranu před přístupem k datům použijte oprávnění systému a šifrování disku.

Windows Hello používá systémové ověření s vlastnícím oknem. Desktopové rozhraní vyžaduje Windows 11 (sestavení 22000) nebo novější; dostupnost závisí na konfiguraci zařízení. Zrušení nebo nedostupnost ověření složky neodemkne. PIN zůstává alternativou.
