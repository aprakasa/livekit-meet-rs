//! Gives the Windows program its icon and the name that the system shows.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        // GPUI looks for the window's icon under this number.
        .set_icon_with_id("assets/icon.ico", "1")
        .set("ProductName", "LiveKit Meet")
        .set("FileDescription", "LiveKit Meet")
        .compile()?;
    Ok(())
}
