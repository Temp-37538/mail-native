//! The files that come with a mail, once out of it. Windows is told that they
//! come from the internet: its antivirus looks at them, and Word or Excel open
//! them without their programs.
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
    // What turns « exe.pdf » around, or cannot be seen.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let kept: String =
        name.chars().filter(|c| !hidden(*c)).map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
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

/// Writes a file, or nothing if Windows refuses it.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)?;
    let marked = mark(path);
    if marked.is_err() {
        let _ = fs::remove_file(path);
    }
    marked
}

/// Where a file is saved, unless told otherwise.
pub fn downloads() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Downloads")).filter(|folder| folder.is_dir())
}

#[cfg(windows)]
fn mark(path: &Path) -> io::Result<()> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
            UI::Shell::{AttachmentServices, IAttachmentExecute},
        },
        core::{GUID, HSTRING, w},
    };
    // By hand first, for a disk or a Windows where the rest does nothing. A
    // key that cannot hold it (FAT) is no reason to refuse.
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    let _ = fs::write(zone, "[ZoneTransfer]\r\nZoneId=3\r\n");

    // SAFETY: COM on this thread, begun and ended here; every object is
    // released before the end, and the strings outlive their calls.
    unsafe {
        let begun = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let checked = (|| {
            let Ok(file) = CoCreateInstance::<_, IAttachmentExecute>(&AttachmentServices, None, CLSCTX_INPROC_SERVER)
            else {
                return Ok(());
            };
            file.SetClientGuid(&GUID::from_u128(0x6f0b6a2e_3c0d_4a57_9d0e_5b1f7c2a9e41))?;
            file.SetLocalPath(&HSTRING::from(path))?;
            file.SetSource(w!("about:internet"))?;
            file.Save()
        })();
        if begun {
            CoUninitialize();
        }
        checked.map_err(|_: windows::core::Error| io::Error::other("Windows a refusé ce fichier"))?;
    }
    // The antivirus may have taken it away without a word.
    if path.exists() { Ok(()) } else { Err(io::Error::other("l'antivirus a retiré ce fichier")) }
}

#[cfg(not(windows))]
fn mark(_: &Path) -> io::Result<()> {
    Ok(())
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
        assert_eq!(safe_name(&format!("{}.pdf", "a".repeat(400))).len(), 104);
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
