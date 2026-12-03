//! File thumbnails from the Windows shell, the same ones Explorer shows:
//! a preview for images, PDFs, videos and documents, the file type's icon
//! for the rest.

use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT,
};
use windows::core::HSTRING;

use crate::shelf::{Rgba, encode_png};

/// A PNG thumbnail of `path`, at most `size` × `size` pixels.
pub fn file_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    // SAFETY: COM is initialised for this thread (a no-op if it already is);
    // the bitmap is created by the shell and freed here.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // The shell parses backslashes only.
        let parsing_name = path.to_string_lossy().replace('/', "\\");
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None).ok()?;
        let side = i32::try_from(size).ok()?;
        let size = SIZE { cx: side, cy: side };
        // Some file types' preview handlers fail instead of falling back to
        // the icon: ask for the icon alone then.
        // Small sizes exactly as asked: Windows' own hand-drawn icon for that
        // size, never a bigger one the web view would have to shrink.
        let flags = if side >= 128 { SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK } else { SIIGBF_RESIZETOFIT };
        let bitmap = factory
            .GetImage(size, flags)
            .or_else(|_| factory.GetImage(size, SIIGBF_ICONONLY))
            .ok()?;
        let pixels = read_bitmap(bitmap);
        let _ = DeleteObject(bitmap.into());
        let image = trim_excess_padding(pixels?);
        encode_png(&image)
    }
}

/// Crops away oversized transparent margins when Windows centers a small
/// legacy icon inside a large 256×256 canvas, keeping a square with ~4% margin.
fn trim_excess_padding(image: Rgba) -> Rgba {
    let (w, h) = (image.width as usize, image.height as usize);
    if w != h || w < 64 {
        return image;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if image.pixels[(y * w + x) * 4 + 3] > 16 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return image;
    }
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    let content = bw.max(bh);
    // Only trim when the visible icon uses less than 72% of the canvas.
    if content * 100 >= w * 72 {
        return image;
    }
    let pad = (content / 16).max(2);
    let side = (content + pad * 2).min(w);
    let cx = (min_x + max_x) / 2;
    let cy = (min_y + max_y) / 2;
    let sx = cx.saturating_sub(side / 2).min(w - side);
    let sy = cy.saturating_sub(side / 2).min(h - side);
    let mut out = Vec::with_capacity(side * side * 4);
    for y in sy..sy + side {
        let row = (y * w + sx) * 4;
        out.extend_from_slice(&image.pixels[row..row + side * 4]);
    }
    Rgba { width: side as u32, height: side as u32, pixels: out }
}

/// The bitmap's pixels as straight (not premultiplied) RGBA, top row first.
unsafe fn read_bitmap(bitmap: HBITMAP) -> Option<Rgba> {
    unsafe {
        let mut info = BITMAP::default();
        let read = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut c_void),
        );
        if read == 0 || info.bmWidth <= 0 || info.bmHeight == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows top to bottom.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (lines > 0).then(|| Rgba::from_premultiplied_bgra(bgra, width as u32, height as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talks to the real Windows shell: run with `cargo test -- --ignored`.
    /// One test on purpose: some preview handlers (Markdown here) fail when
    /// called from several threads at once, which is why the app renders
    /// thumbnails on a single thread.
    #[test]
    #[ignore]
    fn renders_thumbnails_with_the_windows_shell() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let forward_slashes = format!("{}/Cargo.toml", root.display()).replace('\\', "/");
        for path in [
            root.join("icons/128x128@2x.png"),
            root.join("Cargo.toml"),
            root.join("src"),
            root.parent().unwrap().join("README.md"),
            forward_slashes.into(),
        ] {
            let png =
                file_thumbnail(&path, 128).unwrap_or_else(|| panic!("no thumbnail for {path:?}"));
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{path:?}");
        }
    }
}
