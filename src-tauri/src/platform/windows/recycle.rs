//! The Recycle Bin, for the companion's cleaner: how much it holds, and
//! emptying it without Explorer's dialog.

use windows::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO,
    SHQueryRecycleBinW,
};
use windows::core::PCWSTR;

/// Bytes and items in the Recycle Bins of all drives; None when Windows
/// cannot say.
pub fn recycle_bin_size() -> Option<(u64, u64)> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a correctly sized structure; a null root means every drive.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.ok()?;
    Some((
        u64::try_from(info.i64Size).unwrap_or(0),
        u64::try_from(info.i64NumItems).unwrap_or(0),
    ))
}

/// Empties the Recycle Bins of all drives, silently. Emptying an empty bin
/// is an error for Windows; it is not one here.
pub fn empty_recycle_bin() {
    // SAFETY: no window, a null root (every drive), documented flags.
    let result = unsafe {
        SHEmptyRecycleBinW(
            None,
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    if let Err(e) = result {
        log::debug!("could not empty the Recycle Bin: {e}");
    }
}
