use anyhow::{Result, bail, ensure};

// TIFF offsets are relative to the TIFF header. Preserve values byte-for-byte and
// reject structures we cannot safely rewrite. IFD1 is removed and its JPEG
// thumbnail is scrubbed only after checking it overlaps no referenced data.
pub(crate) fn rewrite_exif(input: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    ensure!(
        input.len() <= 1024 * 1024,
        "Metadata EXIF jsou příliš velká"
    );
    let mut out = input.to_vec();
    ensure!(out.len() >= 8, "Poškozená metadata EXIF");
    let le = match &out[..2] {
        b"II" => true,
        b"MM" => false,
        _ => bail!("Nepodporovaný EXIF"),
    };
    fn u16at(b: &[u8], p: usize, le: bool) -> Result<u16> {
        let a: [u8; 2] = b
            .get(p..p + 2)
            .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?
            .try_into()?;
        Ok(if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    }
    fn u32at(b: &[u8], p: usize, le: bool) -> Result<u32> {
        let a: [u8; 4] = b
            .get(p..p + 4)
            .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?
            .try_into()?;
        Ok(if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }
    ensure!(u16at(&out, 2, le)? == 42, "Nepodporovaný formát EXIF");
    let root = u32at(&out, 4, le)? as usize;
    let mut todo = vec![(root, false)];
    let mut visited = Vec::new();
    let mut protected = vec![(0usize, 8usize)];
    let mut thumbnail = None;
    let mut root_next = None;
    let mut total_entries = 0usize;
    while let Some((ifd, is_thumbnail)) = todo.pop() {
        ensure!(
            ifd >= 8 && !visited.contains(&ifd) && visited.len() < 16,
            "Nepodporovaná struktura EXIF"
        );
        visited.push(ifd);
        let count = u16at(&out, ifd, le)? as usize;
        total_entries = total_entries
            .checked_add(count)
            .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?;
        ensure!(total_entries <= 4096, "Příliš mnoho položek EXIF");
        let end = ifd
            .checked_add(2)
            .and_then(|x| x.checked_add(count.checked_mul(12)?))
            .and_then(|x| x.checked_add(4))
            .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?;
        ensure!(end <= out.len(), "Poškozený EXIF");
        protected.push((ifd, end));
        let mut thumb_offset = None;
        let mut thumb_length = None;
        for n in 0..count {
            let p = ifd + 2 + n * 12;
            let tag = u16at(&out, p, le)?;
            let kind = u16at(&out, p + 2, le)?;
            let qty = u32at(&out, p + 4, le)? as usize;
            let unit = match kind {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => bail!("Nepodporovaný typ dat EXIF"),
            };
            let size = qty
                .checked_mul(unit)
                .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?;
            if size > 4 {
                let start = u32at(&out, p + 8, le)? as usize;
                let stop = start
                    .checked_add(size)
                    .ok_or_else(|| anyhow::anyhow!("Poškozený EXIF"))?;
                ensure!(start >= 8 && stop <= out.len(), "Poškozený EXIF");
                protected.push((start, stop));
            }
            // Raster storage through strips or tiles can hide another complete image
            // anywhere in the TIFF. Only the JPEG thumbnail in IFD1 is supported.
            ensure!(
                !matches!(tag, 0x0111 | 0x0117 | 0x0144 | 0x0145)
                    && (is_thumbnail || !matches!(tag, 0x0201 | 0x0202)),
                "Nepodporovaný vložený obraz EXIF"
            );
            if is_thumbnail && (tag == 0x0201 || tag == 0x0202) {
                ensure!(kind == 4 && qty == 1, "Nepodporovaný náhled EXIF");
                let value = u32at(&out, p + 8, le)? as usize;
                if tag == 0x0201 {
                    thumb_offset = Some(value)
                } else {
                    thumb_length = Some(value)
                };
            }
            if !is_thumbnail && matches!(tag, 0x8769 | 0x8825 | 0xa005) {
                ensure!(kind == 4 && qty == 1, "Nepodporovaný odkaz EXIF");
                let ptr = u32at(&out, p + 8, le)? as usize;
                if ptr != 0 {
                    todo.push((ptr, false));
                }
            }
            // SubIFDs are uncommon and can hide embedded images; fail closed.
            ensure!(
                !matches!(tag, 0x014a | 0x927c | 0xc4a5),
                "Nepodporovaná vložená metadata nebo náhled EXIF"
            );
            if !is_thumbnail && matches!(tag, 0x0112 | 0x0100 | 0x0101 | 0xa002 | 0xa003) {
                ensure!(
                    qty == 1 && (kind == 3 || kind == 4),
                    "Nepodporovaná hodnota rozměrů EXIF"
                );
                let value = match tag {
                    0x0112 => 1,
                    0x0100 | 0xa002 => width,
                    _ => height,
                };
                if kind == 3 {
                    ensure!(value <= u16::MAX as u32, "Rozměr nelze uložit do EXIF");
                    let b = if le {
                        (value as u16).to_le_bytes()
                    } else {
                        (value as u16).to_be_bytes()
                    };
                    out[p + 8..p + 10].copy_from_slice(&b);
                } else {
                    let b = if le {
                        value.to_le_bytes()
                    } else {
                        value.to_be_bytes()
                    };
                    out[p + 8..p + 12].copy_from_slice(&b);
                }
            }
        }
        let next = u32at(&out, end - 4, le)? as usize;
        if ifd == root {
            root_next = Some(end - 4);
            if next != 0 {
                todo.push((next, true));
            }
        } else {
            ensure!(next == 0, "Nepodporovaný řetězec EXIF");
        }
        if is_thumbnail {
            match (thumb_offset, thumb_length) {
                (Some(a), Some(n)) if n > 0 => {
                    let b = a
                        .checked_add(n)
                        .ok_or_else(|| anyhow::anyhow!("Poškozený náhled EXIF"))?;
                    ensure!(a >= 8 && b <= out.len(), "Poškozený náhled EXIF");
                    thumbnail = Some((a, b));
                }
                (None, None) => {}
                _ => bail!("Poškozený náhled EXIF"),
            }
        }
    }
    protected.sort_unstable();
    for pair in protected.windows(2) {
        let (a, b) = pair[0];
        let (c, d) = pair[1];
        ensure!(
            b <= c || (a == c && b == d),
            "Překrývající se metadata EXIF"
        );
    }
    if let Some((a, b)) = thumbnail {
        ensure!(
            protected.iter().all(|&(x, y)| b <= x || a >= y),
            "Náhled EXIF překrývá jiná metadata"
        );
        out[a..b].fill(0);
    }
    if let Some(p) = root_next {
        out[p..p + 4].fill(0);
    }
    Ok(out)
}
