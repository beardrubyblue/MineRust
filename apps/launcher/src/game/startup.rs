//! Watch only the child spawned for this launch. Never infer a hang from quiet logs.
use super::Failure;
use std::{process::ExitStatus, time::Duration};
use tokio::{process::Child, sync::mpsc::Receiver, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Ready,
    Slow,
    StopFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Stop,
}

pub(super) async fn wait(
    child: &mut Child,
    control: Receiver<Decision>,
    report: impl FnMut(Event),
) -> Result<ExitStatus, Failure> {
    wait_with(
        child,
        control,
        report,
        ready,
        Duration::from_secs(90),
        Duration::from_millis(500),
    )
    .await
}

async fn wait_with(
    child: &mut Child,
    mut control: Receiver<Decision>,
    mut report: impl FnMut(Event),
    mut probe: impl FnMut(u32) -> bool,
    timeout: Duration,
    interval: Duration,
) -> Result<ExitStatus, Failure> {
    let mut deadline = Some(Instant::now() + timeout);
    loop {
        tokio::select! {
            biased;
            status = child.wait() => return status.map_err(|_| Failure::Wait),
            decision = control.recv() => {
                let Some(decision) = decision else {
                    return child.wait().await.map_err(|_| Failure::Wait);
                };
                if deadline.is_some() {
                    continue;
                }
                match decision {
                    Decision::Wait => deadline = Some(Instant::now() + timeout),
                    Decision::Stop => {
                        // The window might have appeared while the user was confirming.
                        if child.id().is_some_and(&mut probe) {
                            report(Event::Ready);
                            break;
                        }
                        if child.start_kill().is_err() {
                            report(Event::StopFailed);
                            continue;
                        }
                        child.wait().await.map_err(|_| Failure::Wait)?;
                        return Err(Failure::Stopped);
                    }
                }
            }
            _ = tokio::time::sleep(interval) => {
                if child.id().is_some_and(&mut probe) {
                    report(Event::Ready);
                    break;
                }
                if deadline.is_some_and(|at| Instant::now() >= at) {
                    deadline = None;
                    report(Event::Slow);
                }
            }
        }
    }
    child.wait().await.map_err(|_| Failure::Wait)
}

#[cfg(windows)]
fn ready(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsHungAppWindow,
            IsWindowVisible,
        },
    };

    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> i32 {
        // EnumWindows calls us synchronously while the stack-local search is alive.
        unsafe {
            let search = &mut *(data as *mut Search);
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if owner == search.pid
                && IsWindowVisible(window) != 0
                && GetWindow(window, GW_OWNER).is_null()
                && IsHungAppWindow(window) == 0
            {
                search.found = true;
                return 0;
            }
        }
        1
    }
    let mut search = Search { pid, found: false };
    unsafe {
        EnumWindows(Some(visit), (&raw mut search) as LPARAM);
    }
    search.found
}

// Game launch is currently supported on Windows only.
#[cfg(not(windows))]
fn ready(_: u32) -> bool {
    false
}

#[cfg(test)]
pub(crate) fn waiting_child() -> (Child, tokio::process::ChildStdin) {
    let mut cmd = crate::background_command(&std::env::current_exe().unwrap());
    cmd.args(["--exact", "game::startup::tests::background_child"])
        .env("MINERUST_WAITING_CHILD", "1")
        .stdin(std::process::Stdio::piped());
    let mut child = tokio::process::Command::from(cmd)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // Child::wait closes stdin unless it has been taken.
    let release = child.stdin.take().unwrap();
    (child, release)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[test]
    fn background_child() {
        if std::env::var_os("MINERUST_WAITING_CHILD").is_some() {
            std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
        }
    }

    #[tokio::test]
    async fn waiting_extends_the_deadline_and_only_an_explicit_stop_reaps_the_child() {
        let (mut child, _release) = waiting_child();
        let (tx, rx) = mpsc::channel(1);
        let mut warned = 0;
        let result = tokio::time::timeout(
            Duration::from_secs(8),
            wait_with(
                &mut child,
                rx,
                |event| {
                    assert_eq!(event, Event::Slow);
                    warned += 1;
                    tx.try_send(if warned == 1 {
                        Decision::Wait
                    } else {
                        Decision::Stop
                    })
                    .unwrap();
                },
                |_| false,
                Duration::from_millis(40),
                Duration::from_millis(8),
            ),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(Failure::Stopped));
        assert_eq!(warned, 2);
        assert!(child.id().is_none());
    }

    #[tokio::test]
    async fn window_appearing_during_confirmation_suppresses_kill() {
        let (mut child, release) = waiting_child();
        let mut release = Some(release);
        let (tx, rx) = mpsc::channel(1);
        let visible = std::cell::Cell::new(false);
        let mut seen = Vec::new();
        let exit = tokio::time::timeout(
            Duration::from_secs(8),
            wait_with(
                &mut child,
                rx,
                |event| {
                    seen.push(event);
                    match event {
                        Event::Slow => {
                            visible.set(true);
                            tx.try_send(Decision::Stop).unwrap();
                        }
                        Event::Ready => drop(release.take()),
                        Event::StopFailed => panic!("unexpected termination attempt"),
                    }
                },
                |_| visible.get(),
                Duration::from_millis(40),
                Duration::from_millis(8),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(seen, [Event::Slow, Event::Ready]);
        assert!(exit.success());
    }
}
