use super::*;
use crate::{
    app::library::Action as LibraryAction,
    installations::tests::{fixture, plan},
};
use std::{fs, path::Path};

const ID: &str = "1.21.1";

fn sample(root: &Path) -> App {
    let mut app = App::new(root.into(), download::client().unwrap());
    app.prefs.client_id.clear();
    app.loading = false;
    app.releases = example_releases();
    app.plan = Some(Arc::new(plan(root, ID)));
    app
}

fn click(app: &mut App, label: &str) -> Task<Message> {
    let [message] = click_label(app, Size::new(840., 540.), label)
        .try_into()
        .unwrap();
    app.update(message)
}

async fn open_library(app: &mut App) {
    let scan = click(app, "Версии");
    run_task(app, scan).await;
    assert_eq!(app.page, Page::Library);
    assert!(!app.library.scanning);
    assert!(app.library.error.is_none());
}

#[tokio::test]
async fn resume_in_the_library_requires_an_account_and_never_implicitly_plays() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plan = plan(root, ID);
    Lease::install(root, ID).unwrap().begin(&plan).unwrap();
    let mut app = sample(root);
    open_library(&mut app).await;
    assert_eq!(app.library.entries.len(), 1);
    let [message] = click_label(&app, Size::new(840., 540.), "Продолжить")
        .try_into()
        .unwrap();
    assert!(matches!(message, Message::InstallVersion));
    let _ = app.update(message);
    assert_eq!(app.page, Page::Account);
    assert!(app.job.is_none());
    assert!(!plan.files[0].path.exists());
}

#[tokio::test]
async fn standalone_install_requires_an_account_and_never_implicitly_plays() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    open_library(&mut app).await;
    assert!(app.library.entries.is_empty());
    let _ = click(&mut app, "Установить");
    assert_eq!(app.page, Page::Account);
    assert!(app.job.is_none());
    assert!(!dir.path().join("versions").exists());

    // Exercise the completion callback without opening sign-in or starting a JVM.
    let path = fixture(dir.path(), ID, 3);
    open_library(&mut app).await;
    let lease = Arc::new(Lease::install(dir.path(), ID).unwrap());
    let _ = app.job(Job::Download(Target::Install), Task::none());
    let result = app.update(Message::Installed(app.job_id, Ok(Some(lease))));
    run_task(&mut app, result).await;
    assert_eq!(app.page, Page::Library);
    assert!(app.notice.as_ref().unwrap().contains(ID));
    assert!(app.job.is_none());
    assert!(path.join("client.jar").is_file());
    assert_eq!(app.library.entries.len(), 1);
    assert!(Lease::install(dir.path(), ID).is_ok());
}

#[tokio::test]
async fn checking_detects_same_size_corruption_without_modifying_game_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let jar = fixture(dir.path(), ID, 3).join("client.jar");
    fs::write(&jar, b"bad").unwrap();
    open_library(&mut app).await;
    let check = click(&mut app, "Проверить");
    run_task(&mut app, check).await;
    assert_eq!(app.library.checks[ID].missing, 1);
    assert_eq!(fs::read(&jar).unwrap(), b"bad");
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Восстановить").as_slice(),
        [Message::InstallVersion]
    ));
    fs::write(&jar, b"abc").unwrap();
    let check = click(&mut app, "Проверить");
    run_task(&mut app, check).await;
    assert_eq!(app.library.checks[ID].missing, 0);
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Играть").as_slice(),
        [Message::Play]
    ));
    assert!(app.account.is_none());
}

#[tokio::test]
async fn repair_status_survives_navigation_until_the_client_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let jar = fixture(dir.path(), ID, 3).join("client.jar");
    fs::write(&jar, b"bad").unwrap();
    open_library(&mut app).await;
    let _ = click(&mut app, "Игра");
    let check = click(&mut app, "Проверить файлы");
    run_task(&mut app, check).await;
    open_library(&mut app).await;
    assert_eq!(app.library.checks[ID].missing, 1);
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Восстановить").as_slice(),
        [Message::InstallVersion]
    ));
    fs::write(&jar, b"ab").unwrap();
    let refresh = click(&mut app, "Обновить список");
    run_task(&mut app, refresh).await;
    assert!(!app.library.checks.contains_key(ID));
    assert_eq!(app.library.find(ID).unwrap().bytes, 2);
}

#[tokio::test]
async fn offline_removal_needs_current_confirmation_and_refreshes_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let jar = fixture(dir.path(), ID, 3).join("client.jar");
    app.releases.clear();
    app.plan = None;
    open_library(&mut app).await;
    assert_eq!(app.library.entries.len(), 1);
    let ask = Message::Library(LibraryAction::AskRemove(ID.into()));
    let confirm = Message::Library(LibraryAction::ConfirmRemove(ID.into()));
    assert_eq!(app.update(confirm.clone()).units(), 0);
    let _ = app.update(ask.clone());
    let _ = click(&mut app, "Отмена");
    assert!(app.library.confirm.is_none());
    assert_eq!(app.update(confirm.clone()).units(), 0);
    assert!(jar.is_file());
    let _ = app.update(ask.clone());
    let _ = app.update(Message::Go(Page::Home));
    let _ = app.update(confirm);
    assert!(jar.is_file());
    open_library(&mut app).await;
    let _ = app.update(ask);
    let remove = click(&mut app, "Удалить клиент");
    assert_eq!(app.job, Some(Job::Removing));
    assert_eq!(app.update(Message::Play).units(), 0);
    run_task(&mut app, remove).await;
    assert!(app.job.is_none());
    assert!(app.library.entries.is_empty());
    assert!(!jar.exists());
}

#[tokio::test]
async fn selection_is_persisted_and_an_old_scan_cannot_replace_the_new_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    fixture(dir.path(), ID, 3);
    fixture(dir.path(), "1.20.1", 3);
    open_library(&mut app).await;
    let _ = click(&mut app, "Выбрать");
    assert_eq!(Settings::load(dir.path()).unwrap().version, "1.20.1");
    assert_eq!(app.page, Page::Library);
    let scan = app.scan_library();
    run_task(&mut app, scan).await;
    let _ = app.update(Message::Library(LibraryAction::Scanned(1, Ok(vec![]))));
    assert_eq!(app.library.entries.len(), 2);
}
