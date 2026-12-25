//! Takes the app off this computer, but for its own file. The window erases
//! the accounts and the folder of the app; what it holds until it closes, the
//! pages of the mails first, goes with a last process that waits for its end.
use crate::native;
use mail_data::Error;
use mail_store::{Homes, erase_folder};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The word that starts the last process.
pub const LAST: &str = "effacer";

/// What Windows knows of the app, then the rest once the window closes.
pub fn outside() -> Result<(), Error> {
    if !native::forget() {
        return Err(Error::Storage("Windows a refusé d'oublier l'appli.".into()));
    }
    let mut last = Command::new(env::current_exe()?).arg(LAST).stdin(Stdio::piped()).spawn()?;
    // Never closed: Windows does it as this program ends, however it ends.
    std::mem::forget(last.stdin.take());
    Ok(())
}

/// The last process: waits for the window to end, then erases what it held or
/// wrote as it closed.
pub fn finish(data: &Path) {
    let _ = io::stdin().read_to_end(&mut Vec::new());
    // Started by hand, or the person came back: there are mails to keep.
    if Homes::any(data) {
        return;
    }
    let _ = fs::remove_dir_all(data);
    let program = env::current_exe().ok().and_then(|file| Some(file.file_stem()?.to_str()?.to_owned()));
    let Some(program) = program else { return };
    native::forget_window(&program);
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        forget_pages(&local, &program);
    }
}

/// zgx keeps the pages of a program in a folder named after it, and Windows
/// names a second download « Mail (1).exe ».
fn forget_pages(local: &Path, program: &str) {
    for entry in fs::read_dir(local).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| undoubled(name).eq_ignore_ascii_case(undoubled(program))) else {
            continue;
        };
        for inside in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
            if inside.file_name().to_string_lossy().starts_with("WebView2") {
                let _ = erase_folder(&inside.path());
            }
        }
        // Only if nothing else is there.
        let _ = fs::remove_dir(entry.path());
        let _ = fs::remove_dir_all(local.join("zgx").join(name));
    }
}

/// « Mail » for « Mail (1) ».
fn undoubled(name: &str) -> &str {
    let number = |end: &str| end.strip_suffix(')').is_some_and(|end| end.parse::<u32>().is_ok());
    name.rsplit_once(" (").filter(|(_, end)| number(end)).map_or(name, |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_of_the_program_go_and_those_of_others_stay() {
        let local = env::temp_dir().join(format!("mail-pages-{}", std::process::id()));
        let make = |path: &str| fs::create_dir_all(local.join(path)).unwrap();
        ["Mail/WebView2-12/Cache", "Mail (2)/WebView2", "mail/WebView2", "zgx/Mail", "zgx/iptv"]
            .into_iter()
            .for_each(make);
        ["Mailbird/WebView2", "Mail (vieux)/WebView2", "Mail (3)/WebView2", "Mail (3)/autre"]
            .into_iter()
            .for_each(make);
        forget_pages(&local, "Mail (1)");
        let left = |path: &str| local.join(path).exists();
        assert!(!left("Mail") && !left("Mail (2)") && !left("mail") && !left("zgx/Mail") && !left("Mail (3)/WebView2"));
        assert!(
            left("zgx/iptv") && left("Mailbird/WebView2") && left("Mail (vieux)/WebView2") && left("Mail (3)/autre")
        );
        fs::remove_dir_all(local).unwrap();
    }
}
