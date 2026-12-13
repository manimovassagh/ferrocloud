//! A tar archive of a few small files, the way the engine takes files to
//! put into a container.

/// One block of a tar archive.
const BLOCK: usize = 512;

/// An archive holding `files` (name, bytes), readable by everyone.
pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let with_modes: Vec<(&str, &[u8], u32)> = files.iter().map(|(n, b)| (*n, *b, 0o644)).collect();
    archive_with_modes(&with_modes)
}

/// An archive holding `files` (name, bytes, mode), with a folder before
/// the files in it, as engines need to make them.
pub fn archive_with_modes(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    for (name, _, _) in files {
        let mut at = 0;
        while let Some(slash) = name[at..].find('/') {
            let folder = format!("{}/", &name[..at + slash]);
            if !folders.contains(&folder) {
                folders.push(folder);
            }
            at += slash + 1;
        }
    }
    for folder in &folders {
        entry(&mut out, folder, &[], 0o755, b'5');
    }
    for (name, bytes, mode) in files {
        entry(&mut out, name, bytes, *mode, b'0');
    }
    // Two empty blocks end it.
    out.resize(out.len() + 2 * BLOCK, 0);
    out
}

/// One entry: a file (`0`) or a folder (`5`). A name longer than 100
/// bytes goes partly in the header's prefix, as ustar has it.
fn entry(out: &mut Vec<u8>, name: &str, bytes: &[u8], mode: u32, kind: u8) {
    {
        let mut header = [0u8; BLOCK];
        let (prefix, name) = match name.len() {
            0..=100 => ("", name),
            _ => match name[..name.len().min(155)].rfind('/') {
                Some(at) if name.len() - at - 1 <= 100 => (&name[..at], &name[at + 1..]),
                _ => ("", name),
            },
        };
        let name = name.as_bytes();
        header[..name.len().min(100)].copy_from_slice(&name[..name.len().min(100)]);
        let prefix = prefix.as_bytes();
        header[345..345 + prefix.len()].copy_from_slice(prefix);
        octal(&mut header[100..108], u64::from(mode));
        octal(&mut header[108..116], 0);
        octal(&mut header[116..124], 0);
        octal(&mut header[124..136], bytes.len() as u64);
        octal(&mut header[136..148], 0);
        header[156] = kind;
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        // The checksum is summed with its own field taken as spaces.
        header[148..156].copy_from_slice(b"        ");
        let sum: u64 = header.iter().map(|&b| u64::from(b)).sum();
        let text = format!("{sum:06o}\0 ");
        header[148..156].copy_from_slice(text.as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(bytes);
        out.resize(out.len().div_ceil(BLOCK) * BLOCK, 0);
    }
}

/// `value` in octal, filling the field but its last byte, which is NUL.
fn octal(field: &mut [u8], value: u64) {
    let width = field.len() - 1;
    let text = format!("{value:0width$o}");
    field[..width].copy_from_slice(&text.as_bytes()[text.len() - width..]);
    field[width] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_ustar_archive() {
        let tar = archive(&[("init.sql", b"SELECT 1;\n")]);
        assert_eq!(tar.len(), 512 * 4);
        assert_eq!(&tar[..8], b"init.sql");
        assert_eq!(&tar[124..135], b"00000000012");
        assert_eq!(&tar[257..262], b"ustar");
        assert_eq!(&tar[512..522], b"SELECT 1;\n");
        // The checksum: the header's bytes, the field taken as spaces.
        let mut header = tar[..512].to_vec();
        header[148..156].copy_from_slice(b"        ");
        let sum: u64 = header.iter().map(|&b| u64::from(b)).sum();
        let written = std::str::from_utf8(&tar[148..154]).unwrap();
        assert_eq!(u64::from_str_radix(written, 8).unwrap(), sum);
    }
}
