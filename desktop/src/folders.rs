//! Keep the native chooser attached to this desktop window, including on the
//! first visit to a sheet. Each invocation gets its own title and start path.
use eframe::egui::{Context, Id};
use rfd::FileDialog;
use std::path::{Path, PathBuf};

pub fn install(ctx: &Context, dialog: FileDialog) {
    ctx.data_mut(|d| d.insert_temp(Id::new("folder picker"), dialog));
}

// Git's stderr is localized. Check the selected directory only after a failed
// open so an inaccessible location can be distinguished from a Git error.
#[cfg(any(test, target_os = "macos"))]
pub fn open_error(path: &Path, error: std::io::Error) -> std::io::Error {
    use std::io::{Error, ErrorKind};
    match std::fs::read_dir(path).err().map(|e| e.kind()) {
        Some(ErrorKind::PermissionDenied) => Error::other(
            "LuXoGit can't read this folder.\nOpen the repository again and allow access to the selected folder, or choose another location.",
        ),
        Some(ErrorKind::NotFound) => Error::other(
            "This folder is unavailable.\nReconnect its drive or choose the repository's current location.",
        ),
        _ => error,
    }
}

#[test]
fn missing_directory_has_a_recovery_action_but_git_errors_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let message = |path| open_error(path, std::io::Error::other("Git failed")).to_string();
    assert_eq!(message(dir.path()), "Git failed");
    assert!(message(&dir.path().join("missing")).contains("choose"));
}

pub fn pick(ctx: &Context, title: &'static str, start: Option<&Path>) -> Option<PathBuf> {
    let focused = ctx.memory(|m| m.focused());
    let selected = choose(ctx, title, start);
    if selected.is_none()
        && let Some(id) = focused
    {
        ctx.memory_mut(|m| m.request_focus(id));
        ctx.request_repaint();
    }
    selected
}

fn choose(ctx: &Context, title: &'static str, start: Option<&Path>) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(reply) =
        ctx.data_mut(|d| d.remove_temp::<Option<PathBuf>>(Id::new("folder picker")))
    {
        return reply;
    }
    let mut dialog = ctx
        .data(|d| d.get_temp::<FileDialog>(Id::new("folder picker")))
        .unwrap_or_default()
        .set_title(title);
    if let Some(path) = start.filter(|p| p.is_absolute()) {
        dialog = dialog.set_directory(path);
    }
    #[cfg(windows)]
    let _opening = native::on_open(title);
    dialog.pick_folder()
}

#[cfg(windows)]
mod native {
    use eframe::egui::{Rect, Vec2, pos2, vec2};
    use std::cell::Cell;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
            },
            System::Threading::GetCurrentThreadId,
            UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
        },
        core::Owned,
    };

    // The shell can restore a size from another display. Keep a usable saved
    // size when it fits, otherwise scale a landscape layout to the window.
    fn placement(size: Vec2, owner: Rect, work: Rect, scale: f32) -> Rect {
        let minimum = vec2(720., 465.) * scale;
        let limit = (owner.size() * 0.94).max(minimum).min(work.size() * 0.94);
        let size = if size.x >= minimum.x
            && size.y >= minimum.y
            && size.x <= limit.x
            && size.y <= limit.y
            && (1.2..=2.1).contains(&(size.x / size.y))
        {
            size
        } else {
            let ideal = vec2(960., 620.) * scale;
            ideal * (limit / ideal).min_elem().min(1.)
        };
        let origin = (owner.center() - size * 0.5)
            .max(work.min)
            .min(work.max - size);
        Rect::from_min_size(origin, size)
    }

    fn rect(r: RECT) -> Rect {
        Rect::from_min_max(
            pos2(r.left as f32, r.top as f32),
            pos2(r.right as f32, r.bottom as f32),
        )
    }

    // rfd shows a synchronous common dialog on this thread. Listen only for
    // WM_SHOWWINDOW, after the shell restores its size. Dropping the handle
    // removes the callback even if Windows cancels or fails to open it.
    thread_local! {
        static OPENING: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    pub(super) fn on_open(title: &'static str) -> Option<Owned<HHOOK>> {
        OPENING.set(Some(title));
        // SAFETY: local to the calling UI thread, with a static callback.
        unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROC,
                Some(before_show),
                None,
                GetCurrentThreadId(),
            )
            .ok()
            .map(|hook| Owned::new(hook))
        }
    }

    unsafe extern "system" fn before_show(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: for non-negative codes WH_CALLWNDPROC supplies a CWPSTRUCT
        // valid for this callback. We only read it and pass it on unchanged.
        if code >= 0
            && let Some(title) = OPENING.get()
        {
            let msg = unsafe { &*(l.0 as *const CWPSTRUCT) };
            if msg.message == WM_SHOWWINDOW
                && msg.wParam.0 != 0
                && unsafe { GetAncestor(msg.hwnd, GA_ROOT) } == msg.hwnd
            {
                let mut text = [0; 128];
                let n = unsafe { GetWindowTextW(msg.hwnd, &mut text) };
                if text[..n as usize].iter().copied().eq(title.encode_utf16()) {
                    OPENING.set(None);
                    let _ = position(msg.hwnd);
                }
            }
        }
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    fn position(hwnd: HWND) -> windows::core::Result<()> {
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut window, mut dialog) = (RECT::default(), RECT::default());
        // SAFETY: these handles belong to the synchronous picker and its owner.
        // All out parameters point to live buffers of the requested size.
        unsafe {
            let owner = GetWindow(hwnd, GW_OWNER)?;
            let screen = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
            if IsZoomed(hwnd).as_bool() || !GetMonitorInfoW(screen, &mut monitor).as_bool() {
                return Ok(());
            }
            GetWindowRect(owner, &mut window)?;
            GetWindowRect(hwnd, &mut dialog)?;
            let scale = GetDpiForWindow(owner) as f32 / 96.;
            let bounds = placement(
                rect(dialog).size(),
                rect(window),
                rect(monitor.rcWork),
                scale,
            );
            SetWindowPos(
                hwnd,
                None,
                bounds.left().round() as i32,
                bounds.top().round() as i32,
                bounds.width().round() as i32,
                bounds.height().round() as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
    }

    #[test]
    fn corrects_extreme_shapes_but_keeps_a_usable_saved_size() {
        let work = Rect::from_min_size(pos2(0., 0.), vec2(2560., 1400.));
        let owner = Rect::from_min_size(pos2(60., 100.), vec2(2100., 1200.));
        for saved in [vec2(1800., 510.), vec2(740., 980.), vec2(480., 320.)] {
            let rect = placement(saved, owner, work, 1.);
            assert_eq!(rect.size(), vec2(960., 620.));
            assert_eq!(rect.center(), owner.center());
        }
        let saved = vec2(1030., 715.);
        assert_eq!(placement(saved, owner, work, 1.).size(), saved);
    }

    #[test]
    fn fits_a_scaled_picker_on_the_owners_monitor() {
        let work = Rect::from_min_size(pos2(-1920., 0.), vec2(1920., 1040.));
        let owner = Rect::from_min_size(pos2(-1280., -200.), vec2(1930., 1200.));
        let rect = placement(vec2(800., 500.), owner, work, 1.5);
        assert!(work.contains_rect(rect));
        assert_eq!(rect.size(), vec2(1440., 930.));
        let small = Rect::from_min_size(pos2(10., 10.), vec2(800., 480.));
        let compact = placement(vec2(1200., 720.), small, small, 1.);
        assert!(small.contains_rect(compact));
        assert!((1.5..1.6).contains(&compact.aspect_ratio()));
    }
}
