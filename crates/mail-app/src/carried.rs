//! The programs of Pimalaya, carried by the released executable so that it is
//! a single file. They are unpacked into the data folder the first time, and
//! again when a version changes.
use flate2::read::GzDecoder;
use mail_store::Tools;
use std::{
    env::{self, consts::EXE_SUFFIX},
    fs, io,
    path::{Path, PathBuf},
};

/// The gzips that `build.rs` found, by the name of what they hold.
const PACKED: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/outils.rs"));

/// The programs, ready to run. An executable built without them, by a
/// developer, looks for them in the folder `MAIL_OUTILS`.
pub fn tools(data: &Path) -> Result<Tools, String> {
    let tools = tools_beside(data)?;
    if let ([_, ..], Some(home)) = (PACKED, tools.himalaya.parent()) {
        remove_others(home);
    }
    Ok(tools)
}

/// The same for an agent, which may be on another version than the window: it
/// leaves the programs of the window alone.
pub fn tools_beside(data: &Path) -> Result<Tools, String> {
    let folder = match PACKED {
        [] => env::var_os("MAIL_OUTILS").map(PathBuf::from).ok_or("Cette version a été construite sans ses outils.")?,
        packed => unpack(packed, &data.join("outils"))
            .map_err(|error| format!("Impossible d'installer les outils de l'appli : {error}"))?,
    };
    let program = |name: &str| folder.join(format!("{name}{EXE_SUFFIX}"));
    Ok(Tools {
        neverest: program("neverest"),
        himalaya: program("himalaya"),
        ortie: program("ortie"),
        carillon: program("carillon"),
        microsoft: folder.join("microsoft.toml"),
        vault: vault()?,
    })
}

/// What reads and writes the secrets for the other programs: this one, see
/// `main`.
fn vault() -> Result<Vec<String>, String> {
    let program = env::current_exe().map_err(|error| error.to_string())?;
    Ok(vec![program.to_string_lossy().into_owned(), "coffre".into()])
}

/// The checksum and the size a gzip ends with.
fn ending(packed: &[u8]) -> io::Result<(u32, u32)> {
    let [.., a, b, c, d, e, f, g, h] = *packed else { return Err(io::ErrorKind::UnexpectedEof.into()) };
    Ok((u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes([e, f, g, h])))
}

/// Puts the files in a folder named after their checksums, unless they are
/// already there.
fn unpack(packed: &[(&str, &[u8])], folder: &Path) -> io::Result<PathBuf> {
    let mut version = 0u64;
    for (_, bytes) in packed {
        version = version.wrapping_mul(31).wrapping_add(u64::from(ending(bytes)?.0));
    }
    let version = format!("{version:016x}");
    let home = folder.join(&version);
    fs::create_dir_all(&home)?;
    for (name, bytes) in packed {
        let file = home.join(name);
        if fs::metadata(&file)
            .is_ok_and(|found| Ok(found.len()) == ending(bytes).map(|(_, size)| size.into()).or(Err(())))
        {
            continue;
        }
        // Renamed once complete: an interrupted start leaves no broken file.
        let partial = home.join(format!("{name}.{}.partiel", std::process::id()));
        let written = write(bytes, &partial).and_then(|()| fs::rename(&partial, &file));
        if let Err(error) = written {
            let _ = fs::remove_file(&partial);
            return Err(error);
        }
    }
    Ok(home)
}

/// Removes the versions beside this one.
fn remove_others(home: &Path) {
    let others = home.parent().and_then(|folder| fs::read_dir(folder).ok());
    for other in others.into_iter().flatten().flatten().filter(|other| other.path() != home) {
        // Still in use by an older version left open: the next one removes it.
        let _ = fs::remove_dir_all(other.path());
    }
}

fn write(packed: &[u8], file: &Path) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    io::copy(&mut GzDecoder::new(packed), &mut options.open(file)?).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    fn pack(content: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(content).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn unpacks_once_repairs_and_replaces() {
        let folder = env::temp_dir().join(format!("mail-outils-{}", std::process::id()));
        let (one, two, other) = (pack(b"un"), pack(b"deux"), pack(b"trois"));
        let first = unpack(&[("a", &one), ("b", &two)], &folder).unwrap();
        assert_eq!(
            (fs::read(first.join("a")).unwrap(), fs::read(first.join("b")).unwrap()),
            (b"un".into(), b"deux".into())
        );

        fs::write(first.join("b"), b"de").unwrap();
        assert_eq!(unpack(&[("a", &one), ("b", &two)], &folder).unwrap(), first);
        assert_eq!(fs::read(first.join("b")).unwrap(), b"deux");

        let second = unpack(&[("a", &one), ("b", &other)], &folder).unwrap();
        assert_eq!(fs::read(second.join("b")).unwrap(), b"trois");
        assert!(first.exists());
        remove_others(&second);
        assert!(!first.exists() && second.exists());

        let mut damaged = pack(b"quatre");
        damaged[12] ^= 0xff;
        assert!(unpack(&[("a", &damaged)], &folder).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
