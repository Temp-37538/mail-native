//! What the executable carries: the programs of Pimalaya when `MAIL_OUTILS_GZ`
//! names the folder of their gzips, and for Windows an icon and a name. Cross-
//! compiled too: `winresource` then calls the `windres` of MinGW.
use std::{env, fmt::Write, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-env-changed=MAIL_OUTILS_GZ");
    let mut carried = String::from("&[\n");
    if let Ok(folder) = env::var("MAIL_OUTILS_GZ") {
        let mut files: Vec<_> = fs::read_dir(&folder).expect("MAIL_OUTILS_GZ readable").flatten().collect();
        files.sort_by_key(|file| file.file_name());
        for file in files {
            let path = file.path();
            if path.extension().is_some_and(|extension| extension == "gz") {
                println!("cargo:rerun-if-changed={}", path.display());
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                writeln!(carried, "    ({name:?}, include_bytes!({path:?})),").unwrap();
            }
        }
    }
    carried += "]\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("outils.rs"), carried).expect("outils.rs written");

    for icon in ["mail", "tray-dark", "tray-light"] {
        println!("cargo:rerun-if-changed=assets/{icon}.ico");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/mail.ico").set("ProductName", "Mail").set("FileDescription", "Mail");
        // Their numbers are in `native/tray.rs`; the first is the one of the file.
        resource.set_icon_with_id("assets/tray-dark.ico", "2").set_icon_with_id("assets/tray-light.ico", "3");
        resource.compile().expect("icon embedded");
    }
}
