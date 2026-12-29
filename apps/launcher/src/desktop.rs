//! Win32 integration for the single launcher window. A tray icon exists only
//! while the window is hidden. All HWND access stays on the owning UI thread.
use crate::storage;
use iced::{Task, window};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    UI::{
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};
use windows_sys::core::w;

const TRAY: u32 = WM_APP + 307;
const FILE: &str = "window.json";
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static TASKBAR: OnceLock<u32> = OnceLock::new();
static REMEMBER: AtomicBool = AtomicBool::new(false);
static IN_TRAY: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static PLAYING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Placement {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

impl Placement {
    fn load(root: &Path) -> Option<Self> {
        let path = root.join(FILE);
        if !storage::folder(root, false).ok()? || storage::regular(&path).ok()??.len() > 1024 {
            return None;
        }
        let data: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        ((840..=16384).contains(&data.width)
            && (540..=16384).contains(&data.height)
            && data.left.unsigned_abs() <= 65536
            && data.top.unsigned_abs() <= 65536)
            .then_some(data)
    }

    fn save(&self, root: &Path) -> anyhow::Result<()> {
        storage::folder(root, true)?;
        storage::replace(root, FILE, &serde_json::to_vec(self)?)
    }

    fn native(&self) -> WINDOWPLACEMENT {
        WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if self.maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNORMAL
            } as u32,
            rcNormalPosition: RECT {
                left: self.left,
                top: self.top,
                right: self.left + self.width,
                bottom: self.top + self.height,
            },
            ..Default::default()
        }
    }
}

fn save_position(hwnd: HWND) {
    if !REMEMBER.load(Ordering::Relaxed) {
        return;
    }
    let Some(root) = ROOT.get() else { return };
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: hwnd belongs to this callback and placement is writable.
    if unsafe { GetWindowPlacement(hwnd, &mut placement) } != 0 {
        let rect = placement.rcNormalPosition;
        let _ = Placement {
            left: rect.left,
            top: rect.top,
            width: rect.right.saturating_sub(rect.left),
            height: rect.bottom.saturating_sub(rect.top),
            maximized: placement.showCmd == SW_SHOWMAXIMIZED as u32
                || placement.flags & WPF_RESTORETOMAXIMIZED != 0,
        }
        .save(root);
    }
}

pub fn remember(enabled: bool) {
    REMEMBER.store(enabled, Ordering::Relaxed);
}
pub fn playing(active: bool) {
    PLAYING.store(active, Ordering::Relaxed);
}
pub fn quitting() -> bool {
    QUIT.swap(false, Ordering::Relaxed)
}

pub(crate) unsafe fn attach(hwnd: HWND, root: PathBuf, enabled: bool) {
    remember(enabled);
    // SAFETY: called by iced on the owner thread. No application pointers are
    // stored in the callback. SetWindowPlacement uses workspace coordinates.
    unsafe {
        TASKBAR.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
        if SetWindowSubclass(hwnd, Some(callback), TRAY as usize, 0) == 0 {
            return;
        }
        if enabled && let Some(saved) = Placement::load(&root) {
            SetWindowPlacement(hwnd, &saved.native());
        }
    }
    let _ = ROOT.set(root);
}

fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn remove_icon(hwnd: HWND) {
    if IN_TRAY.swap(false, Ordering::Relaxed) {
        // SAFETY: identify our icon by the original HWND and numeric id.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
        }
    }
}

fn hide(hwnd: HWND) -> bool {
    if ROOT.get().is_none() {
        return false;
    }
    if IN_TRAY.load(Ordering::Relaxed) {
        return true;
    }
    let mut data = icon(hwnd);
    data.uFlags = NIF_TIP | NIF_ICON | NIF_MESSAGE;
    data.uCallbackMessage = TRAY;
    for (dst, src) in data.szTip.iter_mut().zip("MineRust".encode_utf16()) {
        *dst = src;
    }
    // SAFETY: the icon is borrowed from the window or is a shared system
    // resource. The shell copies it synchronously. Never hide on failure.
    unsafe {
        data.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON;
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return false;
        }
        IN_TRAY.store(true, Ordering::Relaxed);
        ShowWindow(hwnd, SW_HIDE);
    }
    true
}

fn show(hwnd: HWND) {
    // SAFETY: ShowWindow can synchronously re-enter the subclass. No borrowed
    // state is held. Preserve maximization if the window was already visible.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindow(hwnd, SW_SHOW);
        }
        remove_icon(hwnd);
        SetForegroundWindow(hwnd);
    }
}

fn menu(hwnd: HWND) {
    // SAFETY: the menu and point live until TrackPopupMenu returns. Both
    // strings are static and NUL-terminated. Window closure goes through iced.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            show(hwnd);
            return;
        }
        let disabled = if PLAYING.load(Ordering::Relaxed) {
            MF_GRAYED
        } else {
            0
        };
        AppendMenuW(menu, MF_STRING, 1, w!("Открыть MineRust"));
        AppendMenuW(menu, MF_STRING | disabled, 2, w!("Выйти"));
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match command {
            1 => show(hwnd),
            2 => {
                QUIT.store(true, Ordering::Relaxed);
                if PostMessageW(hwnd, WM_CLOSE, 0, 0) == 0 {
                    QUIT.store(false, Ordering::Relaxed);
                    show(hwnd);
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        TRAY if IN_TRAY.load(Ordering::Relaxed) && wp == 1 => {
            match lp as u32 {
                WM_LBUTTONUP => show(hwnd),
                WM_RBUTTONUP => menu(hwnd),
                _ => {}
            }
            return 0;
        }
        WM_SHOWWINDOW if wp != 0 => remove_icon(hwnd),
        WM_EXITSIZEMOVE => save_position(hwnd),
        WM_DESTROY => {
            save_position(hwnd);
            remove_icon(hwnd);
        }
        WM_NCDESTROY => {
            // SAFETY: unregister this exact callback on its owning window.
            unsafe {
                RemoveWindowSubclass(hwnd, Some(callback), id);
            }
        }
        // Explorer restarted. Restore immediately so there is no unreachable window.
        _ if msg != 0 && TASKBAR.get() == Some(&msg) && IN_TRAY.load(Ordering::Relaxed) => {
            show(hwnd)
        }
        _ => {}
    }
    // SAFETY: forward all unhandled messages to the rest of the subclass chain.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

pub fn to_tray(id: window::Id) -> Task<bool> {
    use window::raw_window_handle::RawWindowHandle;
    window::run(id, |native| {
        if let Ok(handle) = native.window_handle()
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            return hide(win.hwnd.get() as HWND);
        }
        false
    })
}

pub fn restore<Message: Send + 'static>(id: window::Id) -> Task<Message> {
    use window::raw_window_handle::RawWindowHandle;
    window::run(id, |native| {
        if let Ok(handle) = native.window_handle()
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            show(win.hwnd.get() as HWND);
        }
    })
    .discard()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires an interactive Windows shell for the temporary notification icon"]
    fn tray_and_position_on_a_hidden_test_window() {
        let tmp = tempfile::tempdir().unwrap();
        // SAFETY: this test owns a hidden STATIC window until DestroyWindow.
        // It never touches the launcher's mutex, profile, or live windows.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("MineRust test"),
                WS_OVERLAPPEDWINDOW,
                20,
                20,
                910,
                610,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            assert!(!hwnd.is_null());
            attach(hwnd, tmp.path().into(), true);
            assert!(hide(hwnd));
            assert!(IN_TRAY.load(Ordering::Relaxed));
            assert_eq!(IsWindowVisible(hwnd), 0);
            SendMessageW(hwnd, WM_SHOWWINDOW, 1, 0);
            assert!(!IN_TRAY.load(Ordering::Relaxed));
            SendMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
            assert!(Placement::load(tmp.path()).is_some());
            assert!(hide(hwnd));
            assert_ne!(DestroyWindow(hwnd), 0);
            assert!(!IN_TRAY.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn placement_is_separate_and_rejects_bad_dimensions() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        let mut pos = Placement {
            left: -930,
            top: 20,
            width: 900,
            height: 600,
            maximized: true,
        };
        pos.save(folder).unwrap();
        let saved = Placement::load(folder).unwrap();
        assert_eq!(saved, pos);
        assert_eq!(saved.native().rcNormalPosition.right, -30);
        assert_eq!(saved.native().showCmd, SW_SHOWMAXIMIZED as u32);
        assert!(!folder.join("settings.toml").exists());
        pos.width = i32::MAX;
        pos.save(folder).unwrap();
        assert!(Placement::load(folder).is_none());
        std::fs::write(folder.join(FILE), b"{bad").unwrap();
        assert!(Placement::load(folder).is_none());
    }
}
