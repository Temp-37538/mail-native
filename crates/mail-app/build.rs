//! An icon and a name in the executable, which only a Windows build can embed.
fn main() {
    println!("cargo:rerun-if-changed=assets/mail.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/mail.ico").set("ProductName", "Mail").set("FileDescription", "Mail");
        resource.compile().expect("icon embedded");
    }
}
