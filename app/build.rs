//! Windows: embed the Survivatica icon and version information in the
//! executable (Explorer, taskbar, shortcuts). Nothing to do elsewhere: on
//! Linux the window icon is set at run time and the desktop entry lives in
//! `packaging/linux`.

fn main() {
    println!("cargo:rerun-if-changed=../branding/survivatica.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../branding/survivatica.ico");
        res.set("ProductName", "Survivatica");
        res.set("FileDescription", "Survivatica");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}
