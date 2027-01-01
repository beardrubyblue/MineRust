//! Only GUI processes compete for the per-session launcher mutex. A normal
//! second launch activates the existing window. During updates the child waits
//! for its predecessor to release ownership before it can read the profile.
use anyhow::Result;
use iced::{Task, window};
use std::io;
use std::ptr;
#[cfg(test)]
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    UI::WindowsAndMessaging::{
        EnumWindows, GetPropW, IsIconic, IsWindowVisible, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        SetPropW, ShowWindowAsync,
    },
};
use windows_sys::core::{PCWSTR, w};

// Also checked by the Windows installer and uninstaller.
const MUTEX: &str = "Local\\MineRust.Launcher.1";
const WINDOW: PCWSTR = w!("MineRust.Launcher.MainWindow.1");

pub struct Instance(HANDLE);

impl Instance {
    fn acquire(name: &[u16], wait_ms: u32) -> Result<Option<Self>> {
        // SAFETY: name is NUL terminated, the handle is non-inheritable.
        assert_eq!(name.last(), Some(&0));
        let handle = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: handle is live and is either moved to the owner or closed here.
        let result = unsafe { WaitForSingleObject(handle, wait_ms) };
        if matches!(result, WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return Ok(Some(Self(handle)));
        }
        let error = io::Error::last_os_error();
        unsafe { CloseHandle(handle) };
        if result == WAIT_TIMEOUT {
            Ok(None)
        } else {
            Err(error.into())
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the raw handle makes this guard !Send. The acquiring thread
        // is the only one that releases the mutex and closes this handle.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub fn after_game() -> Result<Option<Instance>> {
    // Allow a quick game exit to race with destruction of the original GUI.
    // An already reopened window receives its own process exit notification.
    let name: Vec<_> = MUTEX.encode_utf16().chain([0]).collect();
    Instance::acquire(&name, 2_000)
}

pub fn enter(updating: bool) -> Result<Option<Instance>> {
    let name: Vec<_> = MUTEX.encode_utf16().chain([0]).collect();
    if let Some(owner) = Instance::acquire(&name, if updating { 15_000 } else { 0 })? {
        return Ok(Some(owner));
    }
    // A second click can arrive before iced creates the first native window.
    for _ in 0..60 {
        // SAFETY: EnumWindows runs the callback synchronously. A zero return
        // stops enumeration after the marked launcher has been found.
        if unsafe { EnumWindows(Some(activate), 0) } == 0 {
            return Ok(None);
        }
        if let Some(owner) = Instance::acquire(&name, 50)? {
            return Ok(Some(owner));
        }
    }
    Ok(None)
}

unsafe extern "system" fn activate(hwnd: HWND, _: LPARAM) -> i32 {
    // SAFETY: Windows provided hwnd. Do not select unrelated windows by title
    // or restore a maximized window that has not been minimized.
    unsafe {
        if GetPropW(hwnd, WINDOW).is_null() {
            return 1;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
    0
}

pub fn mark_window<Message: Send + 'static>(
    root: std::path::PathBuf,
    remember: bool,
) -> Task<Message> {
    window::oldest()
        .and_then(move |id| {
            let root = root.clone();
            crate::desktop::with_window(id, move |hwnd| {
                // SAFETY: hwnd is borrowed for this callback. The property is
                // a constant marker and is never dereferenced.
                unsafe {
                    SetPropW(hwnd, WINDOW, ptr::dangling_mut());
                    crate::desktop::attach(hwnd, root, remember);
                }
            })
        })
        .discard()
}

// Only maintain a registration the installer actually created for this path.
// A developer build or a portable copy must not rewrite the installed version.
pub fn sync_display_version() -> Result<()> {
    let path = std::env::current_exe()?;
    let key = windows_registry::CURRENT_USER
        .options()
        .read()
        .write()
        .open(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MineRust")?;
    let registered =
        std::path::PathBuf::from(key.get_string("InstallLocation")?).join("MineRust.exe");
    if path == registered && key.get_string("DisplayVersion")? != crate::updates::CURRENT {
        key.set_string("DisplayVersion", crate::updates::CURRENT)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_owner_and_update_waits_for_handoff() {
        let name: Vec<_> = format!("Local\\MineRust.Test.{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let owner = Instance::acquire(&name, 0).unwrap().unwrap();
        std::thread::scope(|s| {
            let (tx, rx) = std::sync::mpsc::channel();
            let name = &name;
            let child = s.spawn(move || {
                assert!(Instance::acquire(name, 0).unwrap().is_none());
                tx.send(()).unwrap();
                assert!(Instance::acquire(name, 5_000).unwrap().is_some());
            });
            rx.recv_timeout(Duration::from_secs(3)).unwrap();
            drop(owner);
            child.join().unwrap();
        });
        assert!(Instance::acquire(&name, 0).unwrap().is_some());
    }
}
