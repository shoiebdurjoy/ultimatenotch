//! Liquid glass: Windows' own blur of what is behind (the host backdrop,
//! as acrylic uses), drawn by the composition engine in a window of its
//! own just under the island, and clipped to the island's shape with an
//! anti-aliased rounded rectangle of any radius. A window region or
//! Windows' fixed 8 px corners could not match the island's curve; this
//! clip is the same shape, sent as the island animates.
//!
//! The window has no redirection surface: outside the clip it is fully
//! transparent, and it never takes clicks or the keyboard. Everything runs
//! on the GPU; nothing is captured, so screenshots and recordings see the
//! island as you do.

use std::cell::RefCell;
use std::ffi::c_void;

use windows_numerics::Vector2;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionRoundedRectangleGeometry, Compositor, SpriteVisual};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowRect, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, s, w};

/// Lets a window sample the blurred host backdrop.
const DWMWA_USE_HOSTBACKDROPBRUSH: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(17);

struct Layer {
    hwnd: HWND,
    /// Where the window was put last (None: hidden).
    placed: std::cell::Cell<Option<(i32, i32, i32, i32)>>,
    _target: DesktopWindowTarget,
    visual: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
}

struct Glass {
    compositor: Compositor,
    layers: [Option<Layer>; 2],
}

thread_local! {
    // Composition objects belong to the thread that made them (the main one).
    static GLASS: RefCell<Option<Glass>> = const { RefCell::new(None) };
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the default handling for a window that draws nothing itself.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Removes the acrylic accent an earlier version put on a window.
pub fn acrylic(hwnd: HWND, on: bool) {
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        color: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Data {
        attribute: u32,
        data: *mut c_void,
        size: usize,
    }
    type SetComposition = unsafe extern "system" fn(HWND, *mut Data) -> i32;
    // SAFETY: user32's export, checked for presence; layout as the shell uses it.
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return };
        let set: SetComposition = std::mem::transmute(f);
        let mut accent = Accent { state: if on { 4 } else { 0 }, flags: 0, color: 0, animation: 0 };
        let mut data = Data { attribute: 19, data: (&raw mut accent).cast(), size: size_of::<Accent>() };
        set(hwnd, &mut data);
    }
}

fn compositor() -> windows::core::Result<Compositor> {
    // A dispatcher queue for this thread, once; already there is fine.
    let options = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_NONE,
    };
    // SAFETY: plain creation; the controller is kept for the thread's life
    // (the app's main thread).
    if let Ok(controller) = unsafe { CreateDispatcherQueueController(options) } {
        std::mem::forget(controller);
    }
    Compositor::new()
}

fn new_layer(compositor: &Compositor) -> windows::core::Result<Layer> {
    // SAFETY: a plain popup of our own class, then the composition target
    // on it; it lives as long as the app.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("UltimateNotchGlass");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        // Registered once; a second call just fails, harmlessly.
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            class,
            w!("Ultimate Notch glass"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let on: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of::<i32>() as u32);
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = interop.CreateDesktopWindowTarget(hwnd, false)?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
        let shape = compositor.CreateRoundedRectangleGeometry()?;
        visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        target.SetRoot(&visual)?;
        Ok(Layer { hwnd, placed: std::cell::Cell::new(None), _target: target, visual, shape })
    }
}

/// Puts the glass under a shape: `x, y, width, height` in `owner`'s
/// physical window pixels, `radius` its corners. `round_top` false: the
/// top corners are square (the island against the screen's edge). A zero
/// size hides it.
#[allow(clippy::too_many_arguments)]
pub fn place_backdrop(slot: usize, owner: HWND, x: i32, y: i32, width: i32, height: i32, radius: i32, round_top: bool) {
    GLASS.with(|cell| {
        let mut glass = cell.borrow_mut();
        if glass.is_none() {
            match compositor() {
                Ok(compositor) => *glass = Some(Glass { compositor, layers: [None, None] }),
                Err(e) => {
                    log::warn!("liquid glass unavailable: {e}");
                    return;
                }
            }
        }
        let Some(glass) = glass.as_mut() else { return };
        if glass.layers[slot].is_none() {
            match new_layer(&glass.compositor) {
                Ok(layer) => glass.layers[slot] = Some(layer),
                Err(e) => {
                    log::warn!("could not make the glass layer: {e}");
                    return;
                }
            }
        }
        let Some(layer) = glass.layers[slot].as_ref() else { return };
        // SAFETY: windows of this process.
        unsafe {
            if width <= 0 || height <= 0 {
                if layer.placed.take().is_some() {
                    let _ = ShowWindow(layer.hwnd, SW_HIDE);
                }
                return;
            }
            let mut origin = RECT::default();
            if GetWindowRect(owner, &mut origin).is_err() {
                return;
            }
            // The layer covers its owner's window; the shape is drawn inside.
            let (ww, wh) = (origin.right - origin.left, origin.bottom - origin.top);
            let at = (origin.left, origin.top, ww, wh);
            // Moved only when its owner moved; the clip below every frame.
            if layer.placed.get() != Some(at) {
                let _ = SetWindowPos(layer.hwnd, Some(owner), at.0, at.1, ww, wh, SWP_NOACTIVATE);
                let _ = ShowWindow(layer.hwnd, SW_SHOWNOACTIVATE);
                let _ = layer.visual.SetSize(Vector2 { X: ww as f32, Y: wh as f32 });
                layer.placed.set(Some(at));
            }
        }
        let r = radius.clamp(0, height.min(width) / 2) as f32;
        // Square top: the shape starts a radius above, where the window ends.
        let (sy, sh) = if round_top { (y as f32, height as f32) } else { (y as f32 - r, height as f32 + r) };
        let _ = layer.shape.SetOffset(Vector2 { X: x as f32, Y: sy });
        let _ = layer.shape.SetSize(Vector2 { X: width as f32, Y: sh });
        let _ = layer.shape.SetCornerRadius(Vector2 { X: r, Y: r });
    });
}

pub fn hide_backdrop(slot: usize) {
    GLASS.with(|cell| {
        if let Some(glass) = cell.borrow().as_ref()
            && let Some(layer) = glass.layers[slot].as_ref()
        {
            layer.placed.set(None);
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(layer.hwnd, SW_HIDE) };
        }
    });
}

/// Glass drawn inside a window of its own (a desktop widget), under its
/// page: the composition target sits behind the window's content, so the
/// blur needs no second window and keeps the widget's place in the stack.
struct Inner {
    _target: DesktopWindowTarget,
    shape: CompositionRoundedRectangleGeometry,
    visual: SpriteVisual,
}

thread_local! {
    static INNER: RefCell<std::collections::HashMap<isize, Inner>> = RefCell::new(std::collections::HashMap::new());
}

/// Puts the glass under `owner`'s card: `x, y, width, height` in its
/// physical client pixels. Made the first time it is asked for.
pub fn place_inner_glass(owner: HWND, x: i32, y: i32, width: i32, height: i32, radius: i32) {
    INNER.with(|cell| {
        let mut map = cell.borrow_mut();
        let key = owner.0 as isize;
        if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(key) {
            let made = GLASS.with(|g| {
                let mut glass = g.borrow_mut();
                if glass.is_none() {
                    *glass = Some(Glass { compositor: compositor().ok()?, layers: [None, None] });
                }
                let compositor = &glass.as_ref()?.compositor;
                // SAFETY: a live window of this process; the target is kept
                // with it and dropped when the widget goes.
                unsafe {
                    let on: i32 = 1;
                    let _ = DwmSetWindowAttribute(owner, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of::<i32>() as u32);
                    let interop: ICompositorDesktopInterop = compositor.cast().ok()?;
                    let target = interop.CreateDesktopWindowTarget(owner, false).ok()?;
                    let visual = compositor.CreateSpriteVisual().ok()?;
                    visual.SetBrush(&compositor.CreateHostBackdropBrush().ok()?).ok()?;
                    let shape = compositor.CreateRoundedRectangleGeometry().ok()?;
                    visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape).ok()?).ok()?;
                    target.SetRoot(&visual).ok()?;
                    Some(Inner { _target: target, shape, visual })
                }
            });
            match made {
                Some(inner) => {
                    slot.insert(inner);
                }
                None => {
                    log::warn!("could not make a widget's glass");
                    return;
                }
            }
        }
        let Some(inner) = map.get(&key) else { return };
        let r = radius.clamp(0, height.min(width).max(0) / 2) as f32;
        let _ = inner.visual.SetSize(Vector2 { X: (x + width).max(0) as f32, Y: (y + height).max(0) as f32 });
        let _ = inner.shape.SetOffset(Vector2 { X: x as f32, Y: y as f32 });
        let _ = inner.shape.SetSize(Vector2 { X: width.max(0) as f32, Y: height.max(0) as f32 });
        let _ = inner.shape.SetCornerRadius(Vector2 { X: r, Y: r });
    });
}

/// Drops a widget's glass (its window is closing).
pub fn drop_inner_glass(owner: HWND) {
    INNER.with(|cell| {
        cell.borrow_mut().remove(&(owner.0 as isize));
    });
}
