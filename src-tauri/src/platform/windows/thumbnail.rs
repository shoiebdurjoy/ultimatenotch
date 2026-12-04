//! File thumbnails from the Windows shell, the same ones Explorer shows:
//! a preview for images, PDFs, videos and documents, the file type's icon
//! for the rest.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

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
    // Store / MSIX apps (WhatsApp, Photos, Terminal, Notepad, any new Store app):
    // Windows' shell returns a solid plated square tile for `shell:AppsFolder\…`
    // and often a generic blank exe icon for `WindowsApps\…\*.exe`. Read the
    // package's own high-res transparent `altform-unplated` PNG directly first.
    if let Some(png) = appx_unplated_icon(path) {
        return Some(png);
    }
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
        let mut image = trim_excess_padding(pixels?);
        if is_app_icon_path(path) {
            image = round_opaque_square(image);
        }
        encode_png(&image)
    }
}

fn is_app_icon_path(path: &Path) -> bool {
    let s = path.to_string_lossy().to_ascii_lowercase();
    s.starts_with("shell:appsfolder\\")
        || s.ends_with(".exe")
        || s.ends_with(".lnk")
        || s.ends_with(".appref-ms")
}

/// Resolves an MSIX/Store app's package root either from `shell:AppsFolder\<Family>!<App>`
/// (via kernel32 `GetPackagesByPackageFamily` + `GetPackagePathByFullName`) or by walking
/// up from a `WindowsApps\…\*.exe` path to `AppxManifest.xml`.
fn appx_package_root(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("shell:appsfolder\\") {
        let orig_rest = &raw[raw.len() - rest.len()..];
        let (family, _) = orig_rest.split_once('!')?;
        return package_path_for_family(family);
    }
    if lower.contains("\\windowsapps\\") {
        let mut cur = path.parent();
        for _ in 0..4 {
            let dir = cur?;
            if dir.join("AppxManifest.xml").is_file() {
                return Some(dir.to_path_buf());
            }
            cur = dir.parent();
        }
    }
    None
}

fn package_path_for_family(family: &str) -> Option<PathBuf> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPackagesByPackageFamily(
            package_family_name: *const u16,
            count: *mut u32,
            package_full_names: *mut *mut u16,
            buffer_length: *mut u32,
            buffer: *mut u16,
        ) -> u32;
        fn GetPackagePathByFullName(
            package_full_name: *const u16,
            path_length: *mut u32,
            path: *mut u16,
        ) -> u32;
    }
    let fam_w: Vec<u16> = family.encode_utf16().chain(std::iter::once(0)).collect();
    let mut count = 0u32;
    let mut buf_len = 0u32;
    // SAFETY: standard two-call Win32 buffer-sizing pattern.
    unsafe {
        GetPackagesByPackageFamily(fam_w.as_ptr(), &mut count, std::ptr::null_mut(), &mut buf_len, std::ptr::null_mut());
        if count == 0 || buf_len == 0 {
            return None;
        }
        let mut ptrs = vec![std::ptr::null_mut::<u16>(); count as usize];
        let mut buf = vec![0u16; buf_len as usize];
        if GetPackagesByPackageFamily(fam_w.as_ptr(), &mut count, ptrs.as_mut_ptr(), &mut buf_len, buf.as_mut_ptr()) != 0 {
            return None;
        }
        let full_ptr = *ptrs.first()?;
        if full_ptr.is_null() {
            return None;
        }
        let mut path_len = 0u32;
        GetPackagePathByFullName(full_ptr, &mut path_len, std::ptr::null_mut());
        if path_len <= 1 {
            return None;
        }
        let mut path_buf = vec![0u16; path_len as usize];
        if GetPackagePathByFullName(full_ptr, &mut path_len, path_buf.as_mut_ptr()) != 0 {
            return None;
        }
        let end = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
        Some(PathBuf::from(String::from_utf16_lossy(&path_buf[..end])))
    }
}

fn parse_manifest_logo(xml: &str) -> Option<String> {
    for attr in ["Square44x44Logo=\"", "Square150x150Logo=\"", "<Logo>"] {
        if let Some(start) = xml.find(attr) {
            let rest = &xml[start + attr.len()..];
            let end_delim = if attr.starts_with('<') { '<' } else { '"' };
            if let Some(end) = rest.find(end_delim) {
                let val = rest[..end].trim();
                if !val.is_empty() {
                    return Some(val.to_owned());
                }
            }
        }
    }
    None
}

fn score_logo_variant(stem_lower: &str, file_lower: &str) -> Option<u32> {
    if !file_lower.ends_with(".png") {
        return None;
    }
    let without_ext = &file_lower[..file_lower.len() - 4];
    if without_ext != stem_lower && !without_ext.starts_with(&format!("{stem_lower}.")) {
        return None;
    }
    // Skip light-theme and high-contrast variants on our dark Dock/Launcher.
    if file_lower.contains("lightunplated") || file_lower.contains("theme-light") || file_lower.contains("contrast-") {
        return None;
    }
    let mut score = 10u32;
    if file_lower.contains("unplated") {
        score += 10_000;
    }
    if let Some(i) = file_lower.find("targetsize-") {
        let digits: String = file_lower[i + 11..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u32>() {
            score += n.min(512) * 2;
        }
    }
    if let Some(i) = file_lower.find("scale-") {
        let digits: String = file_lower[i + 6..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u32>() {
            score += n.min(800);
        }
    }
    Some(score)
}

fn appx_unplated_icon(path: &Path) -> Option<Vec<u8>> {
    let root = appx_package_root(path)?;
    let xml = std::fs::read_to_string(root.join("AppxManifest.xml")).ok()?;
    let rel = parse_manifest_logo(&xml)?;
    let logo_path = root.join(rel.replace('/', "\\"));
    let dir = logo_path.parent()?;
    let stem = logo_path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let best = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            let score = score_logo_variant(&stem, &name)?;
            Some((score, e.path()))
        })
        .max_by_key(|(s, _)| *s)?;
    // Only short-circuit when we found a real unplated transparent asset;
    // otherwise let the shell + rounded-square fallback handle it.
    if best.0 < 10_000 {
        return None;
    }
    let bytes = std::fs::read(best.1).ok()?;
    (bytes.len() > 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n").then_some(bytes)
}

/// Gives full-bleed opaque square app tiles (Store tiles, legacy square icons)
/// clean anti-aliased macOS-style rounded corners; leaves icons that already
/// have transparent corners completely untouched.
fn round_opaque_square(mut image: Rgba) -> Rgba {
    let (w, h) = (image.width as usize, image.height as usize);
    if w != h || w < 24 {
        return image;
    }
    let alpha = |x: usize, y: usize| image.pixels[(y * w + x) * 4 + 3];
    // Check all 4 corners (inset 1 px to ignore 1 px edge anti-aliasing).
    if alpha(1, 1) < 200 || alpha(w - 2, 1) < 200 || alpha(1, h - 2) < 200 || alpha(w - 2, h - 2) < 200 {
        return image;
    }
    let r = (w as f32 * 0.22).max(4.0);
    let max = (w - 1) as f32;
    for y in 0..h {
        let fy = y as f32;
        let dy = if fy < r { r - fy } else if fy > max - r { fy - (max - r) } else { 0.0 };
        if dy == 0.0 {
            continue;
        }
        for x in 0..w {
            let fx = x as f32;
            let dx = if fx < r { r - fx } else if fx > max - r { fx - (max - r) } else { 0.0 };
            if dx == 0.0 {
                continue;
            }
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r - 0.5 {
                let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
                let idx = (y * w + x) * 4 + 3;
                image.pixels[idx] = ((image.pixels[idx] as f32) * cov).round() as u8;
            }
        }
    }
    image
}

/// Crops away oversized transparent margins (and Windows' 256×256 jumbo
/// frame box around small legacy 32/48 px icons like Mintty/Git Bash),
/// keeping a crisp square with ~4% margin.
fn trim_excess_padding(image: Rgba) -> Rgba {
    let (w, h) = (image.width as usize, image.height as usize);
    if w != h || w < 64 {
        return image;
    }
    let total = w * h;
    let visible = image.pixels.chunks_exact(4).filter(|p| p[3] > 16).count();
    // Windows' 256×256 jumbo frame draws a 1 px faint gray box inset ~10–16 px
    // around a centered 32/48 px icon: total visible pixel coverage is < 18%.
    // Scanning inside the inner 60% (`w/5..w-w/5`) cleanly skips the outer
    // hairline box and crops tightly to the real icon.
    let inset = if w >= 128 && visible * 100 < total * 18 {
        w / 5
    } else if w >= 128 {
        4
    } else {
        0
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in inset..h - inset {
        for x in inset..w - inset {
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
    let side = (content + pad * 2).min(w - inset * 2);
    let cx = (min_x + max_x) / 2;
    let cy = (min_y + max_y) / 2;
    let sx = cx.saturating_sub(side / 2).clamp(inset, w - inset - side);
    let sy = cy.saturating_sub(side / 2).clamp(inset, h - inset - side);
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

    #[test]
    fn picks_high_res_unplated_msix_logo_variant() {
        let xml = r#"<uap:VisualElements Square44x44Logo="Assets\AppList.png" />"#;
        assert_eq!(parse_manifest_logo(xml).as_deref(), Some(r"Assets\AppList.png"));
        let best = [
            "applist.scale-200.png",
            "applist.targetsize-256.png",
            "applist.targetsize-256_altform-lightunplated.png",
            "applist.targetsize-48_altform-unplated.png",
            "applist.targetsize-256_altform-unplated.png",
        ]
        .into_iter()
        .filter_map(|f| Some((score_logo_variant("applist", f)?, f)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, f)| f);
        assert_eq!(best, Some("applist.targetsize-256_altform-unplated.png"));
    }

    #[test]
    fn rounds_opaque_square_tiles_and_keeps_transparent_icons() {
        let solid = Rgba { width: 64, height: 64, pixels: vec![255; 64 * 64 * 4] };
        let rounded = round_opaque_square(solid);
        assert_eq!(rounded.pixels[3], 0, "top-left corner should be masked transparent");
        assert_eq!(rounded.pixels[(32 * 64 + 32) * 4 + 3], 255, "center stays opaque");

        let mut already_round = Rgba { width: 64, height: 64, pixels: vec![255; 64 * 64 * 4] };
        already_round.pixels[(64 + 1) * 4 + 3] = 0;
        let kept = round_opaque_square(already_round);
        assert_eq!(kept.pixels[3], 255, "already-transparent icon is untouched");
    }

    #[test]
    fn crops_legacy_icon_inside_windows_256_frame_box() {
        let w = 256usize;
        let mut pixels = vec![0u8; w * w * 4];
        // Windows 1 px gray frame around the 256×256 canvas.
        for i in 0..w {
            for (x, y) in [(i, 0), (i, w - 1), (0, i), (w - 1, i)] {
                let idx = (y * w + x) * 4;
                pixels[idx..idx + 4].copy_from_slice(&[120, 120, 120, 128]);
            }
        }
        // Small 32×32 legacy icon centered inside.
        for y in 112..144 {
            for x in 112..144 {
                let idx = (y * w + x) * 4;
                pixels[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let cropped = trim_excess_padding(Rgba { width: 256, height: 256, pixels });
        assert!(cropped.width <= 44, "expected tight crop around 32px icon, got {}", cropped.width);
    }

    #[test]
    #[ignore]
    fn qc_real_mintty_icon_cropped_cleanly() {
        let p = Path::new(r"C:\msys64\usr\bin\mintty.exe");
        if !p.exists() {
            return;
        }
        let png = file_thumbnail(p, 256).expect("mintty thumbnail");
        // PNG IHDR width & height live at bytes 16..24 (big-endian u32).
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        println!("QC mintty.exe PNG: {w}x{h} ({} bytes)", png.len());
        assert!(w <= 64 && h <= 64, "mintty should be tightly cropped without 256px frame box, got {w}x{h}");
    }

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
