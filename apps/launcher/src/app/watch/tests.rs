use super::*;
use crate::{
    app::{App, Job, Message},
    download,
    game::waiting_child,
};
use std::io::Write;

const ID: &str = "1.21.1";

#[test]
fn rejects_stale_incomplete_and_unknown_exit_records() {
    let bytes = game::cause::record(18, 123, 0xc0000005, Cause::Heap);
    assert_eq!(
        decode(&bytes, 18, 123),
        Some(Err(Failure::Exit {
            code: Some(0xc0000005_u32 as i32),
            cause: Cause::Heap,
        }))
    );
    assert!(decode(&bytes[..16], 18, 123).is_none());
    assert!(decode(&bytes, 18, 124).is_none());
    assert!(decode(&bytes, 17, 123).is_none());
    let mut invalid = bytes;
    invalid[16] = 255;
    assert!(decode(&invalid, 18, 123).is_none());
}

#[tokio::test]
async fn embedded_monitor_owns_the_version_and_releases_it_after_game_exit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let lease = Lease::install(root, ID).unwrap();
    let (mut child, release) = waiting_child();
    session::record_game(root, ID.into(), &child).unwrap();
    let (pid, created) = session::identity(root, ID).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let state = (root.to_owned(), ID.to_string());
    let mut monitor = Monitor::default();
    assert!(monitor.prepare(Some(&state), &lease, reader).await);
    assert!(monitor.handoff(false));
    drop(lease);
    assert!(active(root, ID));
    assert!(Lease::install(root, ID).is_err());
    let mut manual = App::new(root.to_owned(), download::client().unwrap());
    manual.prefs.client_id.clear();
    let task = manual.begin_session();
    assert_eq!(manual.job, Some(Job::Game));
    assert_eq!(manual.update(Message::Play).units(), 0);
    assert!(!manual.can_restart());
    assert!(
        manual
            .update(Message::CloseRequested(iced::window::Id::unique()))
            .units()
            > 0
    );
    assert!(manual.minimized.is_none());
    assert!(session::matches_game(root, (pid, created)));
    writer.write_all(b"private information").unwrap();
    drop(writer);
    drop(release);
    assert!(child.wait().await.unwrap().success());
    let mut watcher = monitor.watcher.take().unwrap();
    assert!(
        timeout(Duration::from_secs(5), watcher.process.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(!active(root, ID));
    assert_eq!(outcome(root, ID, pid, created), Some(Ok(())));
    assert!(Lease::install(root, ID).is_ok());
    use futures_util::StreamExt;
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let Some(iced_runtime::Action::Output(msg @ Message::Exited(_, Ok(())))) = stream.next().await
    else {
        panic!("no completion for reopened window")
    };
    drop(manual.update(msg));
    assert!(!session::matches_game(root, (pid, created)));
    assert!(manual.job.is_none());
}

#[tokio::test]
async fn startup_crash_preserves_diagnostics_and_offline_return_needs_no_network() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let lease = Lease::install(root, ID).unwrap();
    let (mut child, _release) = waiting_child();
    session::record_game(root, ID.into(), &child).unwrap();
    let (pid, created) = session::identity(root, ID).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let state = (root.to_owned(), ID.to_string());
    let mut monitor = Monitor::default();
    assert!(monitor.prepare(Some(&state), &lease, reader).await);
    writer
        .write_all(b"private text: java.lang.OutOfMemoryError: Java heap space")
        .unwrap();
    drop(writer);
    child.start_kill().unwrap();
    let code = child.wait().await.unwrap().code();
    let failure = Failure::Exit {
        code,
        cause: Cause::Heap,
    };
    assert_eq!(
        monitor
            .finish(Err(Failure::Exit {
                code,
                cause: Cause::Unknown
            }))
            .await,
        Err(failure)
    );
    assert_eq!(outcome(root, ID, pid, created), Some(Err(failure)));
    drop(lease);
    let mut app = App::new(root.to_owned(), download::client().unwrap());
    // Drop all network tasks before their first poll. Restoration is local.
    drop(app.begin_session());
    assert_eq!(app.launch_error, Some(failure));
    assert!(app.error.as_ref().unwrap().contains("памяти"));
    assert!(!session::matches_game(root, (pid, created)));
    assert!(app.recovered_version.is_none());
    assert_eq!(app.prefs.version, ID);
}

#[tokio::test]
async fn offline_after_normal_exit_keeps_the_profile_retryable_and_the_game_closed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let lease = Lease::install(root, ID).unwrap();
    let (mut child, release) = waiting_child();
    session::record_game(root, ID.into(), &child).unwrap();
    let (pid, created) = session::identity(root, ID).unwrap();
    drop(release);
    assert!(child.wait().await.unwrap().success());
    let path = installations::directory(root, ID, false).unwrap();
    storage::replace(
        &path,
        installations::WATCH,
        &game::cause::record(pid, created, 0, Cause::Unknown),
    )
    .unwrap();
    drop(lease);
    let mut app = App::new(root.to_owned(), download::client().unwrap());
    app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
    drop(app.begin_session());
    assert_eq!(app.notice.as_deref(), Some("Игра закрыта"));
    assert_eq!(app.job, Some(Job::Restore));
    drop(app.update(Message::Catalog(app.plan_id, Err("Нет сети".into()))));
    let failure = anyhow::Error::new(crate::auth::Temporary("Нет сети".into()));
    drop(app.update(Message::SignedIn(app.job_id, Err(failure.into()))));
    assert!(app.job.is_none());
    assert!(app.catalog_warning.is_some());
    assert!(app.login.retry.as_ref().is_some_and(|retry| retry.restore));
    assert!(app.account.is_none());
    assert!(Lease::install(root, ID).is_ok());
    drop(app.update(Message::RetryLogin(app.job_id)));
    assert_eq!(app.job, Some(Job::Restore));
    assert!(app.login.after.is_none());
}

#[tokio::test]
async fn unavailable_watcher_keeps_local_console_reader_and_reports_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let lease = Lease::install(root, ID).unwrap();
    let (mut child, release) = waiting_child();
    session::record_game(root, ID.into(), &child).unwrap();
    std::fs::create_dir_all(root.join("cache").join(NAME)).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let state = (root.to_owned(), ID.to_string());
    let mut monitor = Monitor::default();
    assert!(!monitor.prepare(Some(&state), &lease, reader).await);
    assert!(!monitor.handoff(true));
    assert!(child.try_wait().unwrap().is_none());
    writer.write_all(&vec![0; 128 * 1024]).unwrap();
    writer.write_all(b"GLFW error 65542").unwrap();
    drop(writer);
    drop(release);
    assert!(child.wait().await.unwrap().success());
    let result = monitor
        .finish(Err(Failure::Exit {
            code: Some(1),
            cause: Cause::Unknown,
        }))
        .await;
    assert_eq!(
        result,
        Err(Failure::Exit {
            code: Some(1),
            cause: Cause::Graphics
        })
    );
}

#[test]
fn repair_mismatched_companion_before_execution_and_protect_verified_image() {
    let dir = tempfile::tempdir().unwrap();
    let (path, file) = image(dir.path()).unwrap();
    assert!(std::fs::write(&path, "other file").is_err());
    drop(file);
    std::fs::write(&path, "stale").unwrap();
    let (path, _guard) = image(dir.path()).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), IMAGE);
}
