//! Files that come out of a mail. Windows is told that they come from the
//! internet: its antivirus looks at them, and Word or Excel open them without
//! their programs.
use std::{fs, io, path::Path};

/// Writes a file, or nothing if Windows refuses it.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)?;
    or_remove(path)
}

/// Marks a file already written, or takes it away.
pub fn or_remove(path: &Path) -> io::Result<()> {
    let marked = mark(path);
    if marked.is_err() {
        let _ = fs::remove_file(path);
    }
    marked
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_knows_where_a_file_comes_from() {
        let path = std::env::temp_dir().join(format!("mail-marque-{}.pdf", std::process::id()));
        let zone = format!("{}:Zone.Identifier", path.display());
        save(&path, b"%PDF").unwrap();
        assert!(fs::read_to_string(&zone).unwrap().contains("ZoneId=3"));
        // One that another program wrote.
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"%PDF").unwrap();
        assert!(fs::read_to_string(&zone).is_err());
        or_remove(&path).unwrap();
        assert!(fs::read_to_string(&zone).unwrap().contains("ZoneId=3"));
        assert_eq!(fs::read(&path).unwrap(), b"%PDF");
        fs::remove_file(path).unwrap();
    }
}
