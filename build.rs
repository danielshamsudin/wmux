//! Put the wmux icon and version information into wmux.exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/wmux.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/wmux.ico");
        res.set("FileDescription", "wmux terminal multiplexer");
        if let Err(e) = res.compile() {
            // A missing resource compiler must not stop the build: wmux works
            // without an icon.
            println!("cargo:warning=no icon in wmux.exe: {e}");
        }
    }
}
