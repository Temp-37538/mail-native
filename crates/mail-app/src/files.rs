//! The files that come with a mail, once out of it. Windows is told that they
//! come from the internet: its antivirus looks at them, and Word or Excel open
//! them without their programs.
use mail_data::text::{is_hidden, one_line};
pub use mail_store::mark::save;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Shown in the window.
    Picture,
    /// Opened by the program made for it.
    Document,
    /// Could be a program, or is not known: it can be saved, not opened.
    Other,
}

/// Only these open, instead of all but some: a list of what is dangerous is
/// never whole. Web pages are out: they are a common trap.
const DOCUMENTS: [&str; 38] = [
    "pdf", "txt", "csv", "md", "rtf", "log", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "epub",
    "bmp", "tif", "tiff", "heic", "avif", "mp3", "m4a", "wav", "ogg", "flac", "opus", "mp4", "mov", "mkv", "webm",
    "avi", "zip", "7z", "rar", "ics", "vcf", "pages",
];

pub fn kind(name: &str) -> Kind {
    let extension = safe_name(name).rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    match extension.as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp") => Kind::Picture,
        Some(extension) if DOCUMENTS.contains(&extension) => Kind::Document,
        _ => Kind::Other,
    }
}

/// A name chosen by whoever wrote the mail, made one that Windows takes and
/// that shows for what it is.
pub fn safe_name(name: &str) -> String {
    // Without what turns « exe.pdf » around, cannot be seen, or pushes the end
    // out of sight.
    let kept: String = one_line(name)
        .chars()
        .filter(|c| !is_hidden(*c))
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let kept = kept.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    let (stem, extension) = match kept.rsplit_once('.') {
        Some((stem, extension)) if extension.chars().count() <= 12 => (stem, format!(".{extension}")),
        _ => (kept, String::new()),
    };
    let stem: String = stem.chars().take(100).collect();
    let stem = stem.trim_end();
    let device = stem.split('.').next().unwrap_or_default().trim().to_uppercase();
    let numbered = |name: &str| device.strip_prefix(name).is_some_and(|rest| rest.chars().count() == 1);
    let reserved =
        ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*device) || numbered("COM") || numbered("LPT");
    match (stem.is_empty(), reserved) {
        (true, _) => format!("fichier{extension}"),
        (_, true) => format!("_{stem}{extension}"),
        _ => format!("{stem}{extension}"),
    }
}

/// A safe name in two, its extension alone: that part must always be seen.
pub fn parted(name: &str) -> (&str, &str) {
    name.rfind('.').filter(|at| *at > 0).map_or((name, ""), |at| name.split_at(at))
}

/// More than a phone animates, less than what would hold the window: whatever
/// its size, a GIF is drawn whole for each of its frames.
const MOST_PIXELS: u64 = 400_000_000;

/// Whether an image is drawn in no time. The others are read by a reader that
/// has its own limits.
pub fn is_light(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"GIF8") {
        return true;
    }
    let side = |at: usize| bytes.get(at..at + 2).map_or(0, |two| u64::from(u16::from_le_bytes([two[0], two[1]])));
    side(6) * side(8) * frames(bytes) <= MOST_PIXELS
}

/// How many images a GIF has.
fn frames(bytes: &[u8]) -> u64 {
    let colours = |flags: u8| if flags & 0x80 == 0 { 0 } else { 3 << ((flags & 7) + 1) };
    // Blocks of up to 255 bytes, until an empty one.
    let skip = |mut at: usize| {
        while let Some(size @ 1..) = bytes.get(at).copied() {
            at += 1 + usize::from(size);
        }
        at + 1
    };
    let mut at = 13 + bytes.get(10).map_or(0, |flags| colours(*flags));
    let mut frames = 0;
    loop {
        at = match bytes.get(at) {
            Some(0x21) => skip(at + 2),
            Some(0x2c) => {
                frames += 1;
                skip(at + 11 + bytes.get(at + 9).map_or(0, |flags| colours(*flags)))
            }
            _ => return frames,
        }
    }
}

/// Where the files opened are put, each in a folder of its own.
fn opened(data: &Path) -> PathBuf {
    data.join("ouverts")
}

/// Forgets the files opened the last time.
pub fn forget(data: &Path) {
    let _ = fs::remove_dir_all(opened(data));
}

/// Opens a file with the program made for it.
pub fn open(data: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if kind(name) == Kind::Other {
        return Err(io::Error::other("ce type de fichier ne s'ouvre pas d'ici"));
    }
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let folder = opened(data).join(format!("{now}-{}", COUNT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&folder)?;
    let path = folder.join(safe_name(name));
    save(&path, bytes)?;
    open::that_detached(&path)
}

/// Where a file is saved, unless told otherwise.
pub fn downloads() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Downloads")).filter(|folder| folder.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known_opens() {
        assert_eq!(kind("photo.JPG"), Kind::Picture);
        assert_eq!(kind("plan.pdf"), Kind::Document);
        for name in ["a.exe", "facture.pdf.exe", "a.js", "a.lnk", "a.html", "a.svg", "a.docm", "a", "a.pdf.", "a.iso"] {
            let expected = if name == "a.pdf." { Kind::Document } else { Kind::Other };
            assert_eq!(kind(name), expected, "{name}");
        }
    }

    #[test]
    fn a_name_cannot_lie_nor_leave_its_folder() {
        assert_eq!(safe_name("facture\u{202e}fdp.exe"), "facturefdp.exe");
        assert_eq!(kind("facture\u{202e}fdp.exe"), Kind::Other);
        assert_eq!(safe_name("..\\..\\a/b.pdf"), "_.._a_b.pdf");
        assert_eq!(safe_name("a.pdf:b.exe"), "a.pdf_b.exe");
        assert_eq!(safe_name("con.pdf"), "_con.pdf");
        assert_eq!(safe_name("  .. "), "fichier");
        assert_eq!(safe_name(&format!("facture.pdf{}.exe", " ".repeat(80))), "facture.pdf.exe");
        assert_eq!(parted("facture.pdf.exe"), ("facture.pdf", ".exe"));
        assert_eq!(parted("facture"), ("facture", ""));
        assert_eq!(safe_name(&format!("{}.pdf", "a".repeat(400))).len(), 104);
    }

    #[test]
    fn a_heavy_animation_is_not_drawn() {
        let gif = |side: u16, count: usize| {
            let mut gif = b"GIF89a".to_vec();
            gif.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
            // Two colours, then a comment.
            gif.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255, 0x21, 0xfe, 1, b'x', 0]);
            for _ in 0..count {
                gif.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
            }
            gif.push(0x3b);
            gif
        };
        assert_eq!(frames(&gif(10, 7)), 7);
        assert!(is_light(&gif(500, 1000)) && !is_light(&gif(4000, 1000)));
        assert!(zgx_gpu::assets::decode_image(&gif(10, 7)).is_ok());
        for cut in 0..60 {
            is_light(&gif(4000, 1000)[..cut]);
        }
        assert!(is_light(b"\x89PNG"));
    }

    /// A white image, as any program writes them.
    fn png(width: u32, height: u32) -> Vec<u8> {
        use std::io::Write;
        let mut lines = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let line = [vec![0], vec![255; width as usize]].concat();
        (0..height).for_each(|_| lines.write_all(&line).unwrap());
        let header = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 0, 0, 0, 0]].concat();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, bytes) in [(b"IHDR", header), (b"IDAT", lines.finish().unwrap()), (b"IEND", Vec::new())] {
            let named = [&kind[..], &bytes].concat();
            let mut sum = flate2::Crc::new();
            sum.update(&named);
            png.extend([&(bytes.len() as u32).to_be_bytes()[..], &named, &sum.sum().to_be_bytes()].concat());
        }
        png
    }

    #[test]
    fn an_image_too_large_is_refused_and_not_drawn() {
        use zgx_gpu::assets::decode_image;
        assert!(decode_image(&png(4000, 3000)).is_ok(), "une photo de téléphone");
        assert!(decode_image(&png(9000, 2)).is_err() && decode_image(&png(2, 9000)).is_err());
        assert!(decode_image(&png(6000, 6000)).is_err(), "plus de 64 Mo une fois ouverte");
    }

    #[test]
    fn a_file_is_saved_whole() {
        let path = std::env::temp_dir().join(format!("mail-app-{}.txt", std::process::id()));
        save(&path, b"abc").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"abc");
        #[cfg(windows)]
        {
            let zone = fs::read_to_string(format!("{}:Zone.Identifier", path.display())).unwrap();
            assert!(zone.contains("ZoneId=3"), "{zone}");
        }
        fs::remove_file(&path).unwrap();
    }
}
