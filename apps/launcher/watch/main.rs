//! Windows companion embedded in the launcher. No GUI, network, JVM arguments
//! or authentication state. The only persisted data is a fixed exit record.
#![windows_subsystem = "windows"]
#[path = "../src/game/cause.rs"]
mod cause;
use cause::Cause;
use std::{
    env,
    ffi::c_void,
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Command, ExitCode},
    thread,
    time::Duration,
};

type Raw = *mut c_void;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Raw;
    fn GetProcessTimes(
        h: Raw,
        start: *mut u64,
        end: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn WaitForSingleObject(h: Raw, millis: u32) -> u32;
    fn GetExitCodeProcess(h: Raw, code: *mut u32) -> i32;
    fn CreateMutexW(attributes: Raw, owner: i32, name: *const u16) -> Raw;
}

fn invalid() -> io::Error {
    io::Error::other("invalid game session")
}

fn game(pid: u32, expected: u64) -> io::Result<OwnedHandle> {
    // SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION. Never request termination.
    let raw = unsafe { OpenProcess(0x0010_1000, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // OpenProcess returned an owned handle. Retain the same object across PID reuse.
    let owned = unsafe { OwnedHandle::from_raw_handle(raw) };
    let (mut start, mut end, mut kernel, mut user) = (0, 0, 0, 0);
    if unsafe { GetProcessTimes(raw, &mut start, &mut end, &mut kernel, &mut user) } == 0
        || start != expected
    {
        return Err(invalid());
    }
    Ok(owned)
}

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let launcher = PathBuf::from(args.next().ok_or_else(invalid)?);
    let version = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or_else(invalid)?;
    let pid: u32 = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(invalid)?;
    let created: u64 = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(invalid)?;
    if args.next().is_some()
        || !launcher.is_absolute()
        || !launcher.is_file()
        || version.len() > 32
        || version
            .split('.')
            .any(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(invalid());
    }
    let child = game(pid, created)?;
    // The setup wizard checks for this object in addition to the UI mutex.
    let name: Vec<_> = "Local\\MineRust.Playing.1\0".encode_utf16().collect();
    let raw = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let setup_guard = unsafe { OwnedHandle::from_raw_handle(raw) };
    let root = env::current_dir()?;
    let mut result = File::options()
        .write(true)
        .open(root.join("versions").join(&version).join(".minerust.watch"))?;
    result.try_lock()?;
    if result.metadata()?.len() != 0 {
        return Err(invalid());
    }
    // stdin carries only the UI decision. The independent anonymous pipe on
    // the third standard handle carries the game's combined stdout and stderr.
    let output = File::from(io::stderr().as_handle().try_clone_to_owned()?);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || {
            let _ = tx.send(cause::drain(output));
        })?;
    io::stdout().write_all(b"R")?;
    io::stdout().flush()?;
    let mut decision = [0];
    let committed =
        io::stdin().read_exact(&mut decision).is_ok() && matches!(decision[0], b'R' | b'H');
    // A window can take a long time to appear. Until the decision, the GUI
    // owns the startup timeout, explicit stop and any earlier failure.
    if unsafe { WaitForSingleObject(child.as_raw_handle(), u32::MAX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut code = 0;
    if unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let cause = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let bytes = cause::record(pid, created, code, cause);
    let saved = result.write_all(&bytes).and_then(|()| result.sync_data());
    drop(result);
    drop(setup_guard);
    if committed && (decision[0] == b'R' || code != 0) {
        use std::process::Stdio;
        // Only the launcher's own absolute path from the parent is used. Do
        // not propagate our redirected handles to the restored UI.
        Command::new(launcher)
            .arg("--after-game")
            .arg(pid.to_string())
            .arg(created.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    saved
}

fn main() -> ExitCode {
    if run().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
