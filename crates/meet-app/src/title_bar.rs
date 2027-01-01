//! The colour of the title bar that Windows draws.

use anyhow::{Error, Result, bail};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{FALSE, HWND, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

/// GPUI lets the title bar follow the system, and only offers a choice on macOS.
pub fn set_dark(window: &Window, is_dark: bool) -> Result<()> {
    let handle = HasWindowHandle::window_handle(window).map_err(Error::msg)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        bail!("not a Win32 window");
    };
    let value = if is_dark { TRUE } else { FALSE };
    let size = u32::try_from(size_of_val(&value))?;
    #[expect(unsafe_code, reason = "Windows has no safe interface for this")]
    // SAFETY: `window` is borrowed, so its handle is valid, and the attribute
    // is a `BOOL`, which `value` is and outlives the call.
    unsafe {
        DwmSetWindowAttribute(
            HWND(handle.hwnd.get() as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size,
        )?;
    }
    Ok(())
}
