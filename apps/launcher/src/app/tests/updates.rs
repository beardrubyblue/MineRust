use super::updater::{Action as UpdateAction, State};
use super::*;
use crate::updates::{Check, tests::update};

fn click(app: &mut App, label: &str) -> Task<Message> {
    let [msg] = click_label(app, Size::new(840., 540.), label)
        .try_into()
        .unwrap();
    app.update(msg)
}

#[test]
fn checking_github_never_blocks_play_or_overrides_mojang_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.loading = false;
    let _ = app.update(Message::Go(Page::Settings));
    let task = click(&mut app, "Проверить обновления");
    assert!(matches!(app.updater.state, State::Checking));
    assert!(app.job.is_none());
    assert_eq!(app.update_launcher(UpdateAction::Check).units(), 0);
    app.job = Some(Job::Game);
    app.error = Some("Minecraft Services 403".into());
    let _ = app.update(Message::Update(UpdateAction::Checked(1, None)));
    assert_eq!(app.job, Some(Job::Game));
    assert_eq!(app.error.as_deref(), Some("Minecraft Services 403"));
    assert!(matches!(app.updater.state, State::Unreachable));
    drop(task);
}

#[test]
fn two_click_update_cancels_independently_and_rejects_stale_completions() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.loading = false;
    let _check = app.update_launcher(UpdateAction::Check);
    let release = update(b"abc");
    let _ = app.update_launcher(UpdateAction::Checked(1, Some(Check::Available(release))));
    app.job = Some(Job::Starting);
    app.prefs.minimize_on_launch = true;
    app.prefs.release_memory = true;
    assert_eq!(app.update_launcher(UpdateAction::Download).units(), 0);
    assert!(!app.updater.downloading());
    app.job = None;
    let first = click(&mut app, "Обновить");
    assert!(app.job.is_none() && app.updater.downloading());
    assert_eq!(app.update_launcher(UpdateAction::Download).units(), 0);
    assert_eq!(app.update_launcher(UpdateAction::Restart).units(), 0);
    let _ = app.job(Job::Download(Target::Play), Task::none());
    app.progress = Progress::single_file(500);
    let State::Downloading(_, progress) = &app.updater.state else {
        panic!()
    };
    let progress = progress.clone();
    let _ = app.update(Message::Update(UpdateAction::Pause(1, true)));
    assert!(!progress.transfer().unwrap().paused);
    let _ = app.update(Message::Update(UpdateAction::Pause(2, true)));
    assert!(progress.transfer().unwrap().paused);
    assert!(!app.progress.transfer().unwrap().paused);
    let _ = app.update(Message::Pause(app.job_id, true));
    let _ = app.update(Message::Update(UpdateAction::Pause(2, false)));
    assert!(!progress.transfer().unwrap().paused);
    assert!(app.progress.transfer().unwrap().paused);
    let _ = app.update(Message::Update(UpdateAction::Cancel));
    assert!(app.abort.is_some());
    assert!(matches!(app.updater.state, State::Available(_)));
    drop(first);
    let _second = click(&mut app, "Обновить");
    let _ = app.update(Message::Update(UpdateAction::Downloaded(2, true)));
    assert!(app.updater.downloading());
    let _ = app.update(Message::Update(UpdateAction::Downloaded(4, true)));
    assert!(matches!(app.updater.state, State::Ready(_)));
    for job in [
        Job::Login,
        Job::Download(Target::Install),
        Job::Starting,
        Job::Game,
        Job::Removing,
    ] {
        app.job = Some(job);
        assert!(click_label(&app, Size::new(840., 540.), "Перезапустить").is_empty());
        assert_eq!(app.update_launcher(UpdateAction::Restart).units(), 0);
        assert_eq!(app.job, Some(job));
    }
    app.abort = None;
    app.job = None;
    let _ = app.update(Message::Go(Page::Settings));
    let _ = app.update(Message::Memory(7));
    assert_eq!(app.update_launcher(UpdateAction::Restart).units(), 0);
    let _ = app.update(Message::Go(Page::Home));
    // Never poll the task or touch the running executable during a GUI test.
    let restart = click(&mut app, "Перезапустить");
    assert_eq!(app.job, Some(Job::Restarting));
    assert_eq!(app.update(Message::Play).units(), 0);
    assert_eq!(app.update_launcher(UpdateAction::Restart).units(), 0);
    assert_eq!(
        app.update(Message::CloseRequested(window::Id::unique()))
            .units(),
        0
    );
    let _ = app.update_launcher(UpdateAction::Restarted(5, false));
    assert!(app.job.is_none() && matches!(app.updater.state, State::RestartFailed));
    drop(restart);
}
