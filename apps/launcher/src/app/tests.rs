use super::*;

#[test]
fn no_client_id_opens_setup_without_network_login() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.prefs.client_id.clear();
    let _ = app.update(Message::Login);
    assert_eq!(app.page, Page::Account);
    assert!(app.job.is_none());
    let _ = app.update(Message::Go(Page::Registration));
    let _ = app.update(Message::EditId("bad".into()));
    let _ = app.update(Message::Save(true));
    assert!(app.error.is_some());
    assert_eq!(app.page, Page::Registration);
    assert!(!dir.path().join("settings.toml").exists());
}

#[test]
fn cancellation_and_late_results_do_not_start_a_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    let _ = app.job(Job::Download, Task::none());
    let old_id = app.job_id;
    let _ = app.update(Message::Play);
    assert_eq!(app.job, Some(Job::Download));
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::Installed(old_id, Ok(())));
    assert!(app.job.is_none());
    assert!(app.error.is_none());
    app.plan_id = 2;
    let _ = app.update(Message::Prepared(1, Err("старый ответ".into())));
    assert!(app.error.is_none());
}
