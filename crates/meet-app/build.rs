//! Gives the Windows program its icon and the name that the system shows.

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    if let Err(err) = embed_icon() {
        println!("cargo::error=could not embed the icon: {err}");
    }
}

#[cfg(windows)]
fn embed_icon() -> std::io::Result<()> {
    winresource::WindowsResource::new()
        // GPUI looks for the window's icon under this number.
        .set_icon_with_id("assets/icon.ico", "1")
        .set("ProductName", "LiveKit Meet")
        .set("FileDescription", "LiveKit Meet")
        .compile()
}
