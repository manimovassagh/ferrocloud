//! Reading zip archives: a function's code and its layers come as one.
//! Stored and deflated files, with Zip64 sizes; the Unix modes in it are
//! kept, so a `bootstrap` stays one that runs.

/// One file in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path, with `/` between folders.
    pub name: String,
    pub bytes: Vec<u8>,
    /// Its Unix mode bits: `0o755` for one that runs.
    pub mode: u32,
}

/// The most an archive may hold once unpacked, as Lambda allows.
pub const MAX_UNPACKED: u64 = 250 * 1024 * 1024;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The files of a zip archive, folders left out.
pub fn read(archive: &[u8]) -> Result<Vec<File>, String> {
    let bad = || "the zip archive is damaged or isn't one".to_owned();
    // The end record is in the last 64 KiB and 22 bytes.
    let from = archive.len().saturating_sub(22 + 65_535);
    let end = (from..archive.len().saturating_sub(21))
        .rev()
        .find(|&at| u32_at(archive, at) == Some(0x0605_4b50))
        .ok_or_else(bad)?;
    let mut count = u64::from(u16_at(archive, end + 10).ok_or_else(bad)?);
    let mut offset = u64::from(u32_at(archive, end + 16).ok_or_else(bad)?);
    // Zip64: the real numbers are in another record before it.
    if (count == 0xFFFF || offset == 0xFFFF_FFFF)
        && end >= 20
        && u32_at(archive, end - 20) == Some(0x0706_4b50)
    {
        let at = u64_at(archive, end - 12).ok_or_else(bad)? as usize;
        if u32_at(archive, at) == Some(0x0606_4b50) {
            count = u64_at(archive, at + 32).ok_or_else(bad)?;
            offset = u64_at(archive, at + 48).ok_or_else(bad)?;
        }
    }
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut at = usize::try_from(offset).map_err(|_| bad())?;
    for _ in 0..count {
        if u32_at(archive, at) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let made_by = u16_at(archive, at + 4).ok_or_else(bad)?;
        let method = u16_at(archive, at + 10).ok_or_else(bad)?;
        let mut packed = u64::from(u32_at(archive, at + 20).ok_or_else(bad)?);
        let mut size = u64::from(u32_at(archive, at + 24).ok_or_else(bad)?);
        let name_len = usize::from(u16_at(archive, at + 28).ok_or_else(bad)?);
        let extra_len = usize::from(u16_at(archive, at + 30).ok_or_else(bad)?);
        let comment_len = usize::from(u16_at(archive, at + 32).ok_or_else(bad)?);
        let external = u32_at(archive, at + 38).ok_or_else(bad)?;
        let mut local = u64::from(u32_at(archive, at + 42).ok_or_else(bad)?);
        let name_bytes = archive.get(at + 46..at + 46 + name_len).ok_or_else(bad)?;
        let name = String::from_utf8_lossy(name_bytes).replace('\\', "/");
        let extra = archive
            .get(at + 46 + name_len..at + 46 + name_len + extra_len)
            .ok_or_else(bad)?;
        // Zip64's sizes, in the order of those that didn't fit.
        let mut e = 0;
        while e + 4 <= extra.len() {
            let id = u16_at(extra, e).unwrap_or(0);
            let len = usize::from(u16_at(extra, e + 2).unwrap_or(0));
            if id == 1 {
                let mut field = e + 4;
                for value in [&mut size, &mut packed, &mut local] {
                    if *value == 0xFFFF_FFFF {
                        *value = u64_at(extra, field).ok_or_else(bad)?;
                        field += 8;
                    }
                }
            }
            e += 4 + len;
        }
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') {
            continue;
        }
        if name.starts_with('/') || name.split('/').any(|part| part == "..") {
            return Err(format!(
                "the zip archive has a file outside its folder: {name}"
            ));
        }
        total += size;
        if total > MAX_UNPACKED {
            return Err(format!(
                "the code is larger than {} MiB unpacked",
                MAX_UNPACKED / 1024 / 1024
            ));
        }
        let local = usize::try_from(local).map_err(|_| bad())?;
        if u32_at(archive, local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let start = local
            + 30
            + usize::from(u16_at(archive, local + 26).ok_or_else(bad)?)
            + usize::from(u16_at(archive, local + 28).ok_or_else(bad)?);
        let data = archive
            .get(start..start + usize::try_from(packed).map_err(|_| bad())?)
            .ok_or_else(bad)?;
        let bytes = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, size as usize)
                .map_err(|_| format!("{name} in the zip archive can't be unpacked"))?,
            other => {
                return Err(format!(
                    "{name} in the zip archive is packed a way ferrocloud can't unpack ({other})"
                ));
            }
        };
        // Made on Unix: the mode is in the top half of the attributes.
        let mode = match (made_by >> 8, external >> 16) {
            (3, mode) if mode & 0o777 != 0 => mode & 0o777,
            _ => 0o644,
        };
        files.push(File { name, bytes, mode });
    }
    Ok(files)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A zip of stored files (name, bytes, mode), for tests.
    pub fn stored(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, bytes, mode) in files {
            let offset = out.len() as u32;
            let size = bytes.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(bytes);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&((mode | 0o100_000) << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let at = out.len() as u32;
        let count = files.len() as u16;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn reads_stored_files_and_modes() {
        let zip = stored(&[
            ("app.py", b"print(1)\n", 0o644),
            ("bin/bootstrap", b"#!/bin/sh\n", 0o755),
        ]);
        let files = read(&zip).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "app.py");
        assert_eq!(files[0].bytes, b"print(1)\n");
        assert_eq!(files[1].mode, 0o755);
    }

    #[test]
    fn reads_deflated_files() {
        // A zip `zip -X` made of "hello.txt" holding "hello hello hello\n".
        let data = miniz_oxide::deflate::compress_to_vec(b"hello hello hello\n", 6);
        let mut zip = stored(&[("hello.txt", &data, 0o644)]);
        // Mark it deflated, with its unpacked size, in both headers.
        zip[8] = 8;
        zip[22..26].copy_from_slice(&18u32.to_le_bytes());
        let central = zip.len() - 22 - (46 + 9);
        zip[central + 10] = 8;
        zip[central + 24..central + 28].copy_from_slice(&18u32.to_le_bytes());
        let files = read(&zip).unwrap();
        assert_eq!(files[0].bytes, b"hello hello hello\n");
    }

    #[test]
    fn refuses_damage_and_escapes() {
        assert!(read(b"not a zip").is_err());
        assert!(read(&stored(&[("../etc/passwd", b"x", 0o644)])).is_err());
    }
}
