use super::*;
use crate::{
    app::library::Action as LibraryAction,
    installations::tests::{fixture, plan},
};
use std::{fs, path::Path};

const ID: &str = "1.21.1";

fn sample(root: &Path) -> App {
    // Keep the catalog connectivity probe local in offline widget tests.
    let http = reqwest::Client::builder()
        .no_proxy()
        .resolve("piston-meta.mojang.com", "127.0.0.1:1".parse().unwrap())
        .build()
        .unwrap();
    let mut app = App::new(root.into(), http);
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

#[test]
fn settings_show_only_memory_java_and_window_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let _ = click(&mut app, "Настройки");
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    for size in [Size::new(840., 540.), Size::new(1040., 654.)] {
        let (_, labels) = layout(&app, size, &mut renderer);
        for tab in ["Память", "Менеджер Java", "Поведение окна"] {
            labels.bounds(tab);
        }
        assert!(
            !labels
                .text
                .iter()
                .any(|(s, _)| s == "Загрузки" || s == "Скорость загрузки")
        );
    }
}

#[tokio::test]
async fn file_check_keeps_the_library_visible_and_logs_issues_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    open_library(&mut app).await;
    let check = click(&mut app, "check-selected");
    run_task(&mut app, check).await;
    assert_eq!(app.page, Page::Library);
    assert!(app.notice.as_ref().unwrap().contains("Скачать"));
    let log = app.journal.report();
    assert!(log.contains("java.exe не найден"));
    assert!(log.contains("Каталог Mojang недоступен"));
    assert!(log.contains("потребуется вход в Microsoft"));
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    for size in [Size::new(840., 540.), Size::new(1040., 654.)] {
        let (_, labels) = layout(&app, size, &mut renderer);
        assert!(
            !labels
                .text
                .iter()
                .any(|(s, _)| s == "Готовность к запуску" || s == "К списку версий")
        );
        assert!(matches!(
            click_label(&app, size, "Обновить список").as_slice(),
            [Message::Library(LibraryAction::Refresh)]
        ));
        assert!(matches!(
            click_label(&app, size, "Установить").as_slice(),
            [Message::InstallVersion]
        ));
    }
    assert!(app.account.is_none());
    assert!(!dir.path().join("runtime").exists());
}

#[tokio::test]
async fn home_keeps_maintenance_in_the_picker_and_versions_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let size = Size::new(840., 540.);
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let (_, labels) = layout(&app, size, &mut renderer);
    for label in [
        "Среда Java",
        "Mojang",
        "Всего",
        "Проверить файлы",
        "Обновить список",
        "Обновить каталог",
    ] {
        assert!(
            !labels.text.iter().any(|(s, _)| s.contains(label)),
            "{label}"
        );
    }
    for page in [Page::Home, Page::Library] {
        if page == Page::Library {
            open_library(&mut app).await;
            assert!(matches!(
                click_label(&app, size, "check-selected").as_slice(),
                [Message::Inspect]
            ));
        }
        let _ = click(
            &mut app,
            if page == Page::Library {
                "Добавить версию"
            } else {
                "Версия игры"
            },
        );
        let (_, menu) = layout(&app, size, &mut renderer);
        for (text, _) in &menu.text {
            assert!(!text.contains("Mojang") && !text.contains("4 версии"));
            assert_ne!(text, "Обновить каталог");
            assert_ne!(text, "0");
        }
        assert!(matches!(
            click_label(&app, size, versions::REFRESH).as_slice(),
            [Message::Reload]
        ));
        let _ = app.update(Message::DismissVersions);
    }
}

#[test]
fn refreshing_the_catalog_keeps_play_controls_in_place_and_offers_retry_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let size = Size::new(840., 540.);
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let (_, ready) = layout(&app, size, &mut renderer);
    let _ = click(&mut app, "Версия игры");
    let _ = click(&mut app, versions::REFRESH);
    assert!(app.picker.is_none() && app.loading);
    let (_, loading) = layout(&app, size, &mut renderer);
    for label in ["Версия игры", "Память", "Играть"] {
        assert_eq!(ready.bounds(label), loading.bounds(label));
    }
    assert!(click_label(&app, size, "Играть").is_empty());
    let _ = click(&mut app, "Версия игры");
    assert!(click_label(&app, size, versions::REFRESH).is_empty());
    let _ = app.update(Message::DismissVersions);
    let _ = app.update(Message::Catalog(app.plan_id, Err("Нет сети".into())));
    assert!(matches!(
        click_label(&app, size, "Повторить").as_slice(),
        [Message::Reload]
    ));
    assert!(matches!(
        click_label(&app, size, "Играть").as_slice(),
        [Message::Play]
    ));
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
    let check = click(&mut app, "check-1.21.1");
    run_task(&mut app, check).await;
    assert_eq!(app.library.checks[ID].missing, 1);
    assert_eq!(fs::read(&jar).unwrap(), b"bad");
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Восстановить").as_slice(),
        [Message::InstallVersion]
    ));
    fs::write(&jar, b"abc").unwrap();
    let check = click(&mut app, "check-1.21.1");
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
    let check = click(&mut app, "check-1.21.1");
    run_task(&mut app, check).await;
    let _ = click(&mut app, "Игра");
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
    for size in [Size::new(840., 540.), Size::new(1040., 654.)] {
        assert!(click_label(&app, size, "Версия игры").is_empty());
        assert!(matches!(click_label(&app, size, "1.20.1").as_slice(),
            [Message::Library(LibraryAction::Choose(id))] if id == "1.20.1"));
        assert!(matches!(click_label(&app, size, "check-1.20.1").as_slice(),
            [Message::Library(LibraryAction::Check(id))] if id == "1.20.1"));
    }
    let _ = click(&mut app, "1.20.1");
    assert_eq!(Settings::load(dir.path()).unwrap().version, "1.20.1");
    assert_eq!(app.page, Page::Library);
    let scan = app.scan_library();
    run_task(&mut app, scan).await;
    let _ = app.update(Message::Library(LibraryAction::Scanned(1, Ok(vec![]))));
    assert_eq!(app.library.entries.len(), 2);
}

#[tokio::test]
async fn choosing_a_local_row_offline_never_reuses_a_different_launch_plan() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    fixture(dir.path(), "1.20.1", 3);
    app.releases.clear();
    open_library(&mut app).await;
    let _ = click(&mut app, "1.20.1");
    assert_eq!(app.prefs.version, "1.20.1");
    assert!(app.plan.is_none() && app.fallback.is_none() && app.picker.is_none());
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Повторить").as_slice(),
        [Message::Reload]
    ));
    let _ = app.update(Message::Library(LibraryAction::Choose("1.19.4".into())));
    assert_eq!(app.prefs.version, "1.20.1");
}

#[tokio::test]
async fn inline_catalog_preserves_search_and_back_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    open_library(&mut app).await;
    let _ = click(&mut app, "Добавить версию");
    let _ = click(&mut app, "К моим версиям");
    assert!(app.picker.is_none() && app.page == Page::Library);
    let _ = click(&mut app, "Добавить версию");
    let _ = app.update(Message::FilterVersions("1.20".to_owned()));
    let _ = click(&mut app, "1.20.1");
    assert!(app.picker.is_none() && app.page == Page::Library);
    assert_eq!(app.prefs.version, "1.20.1");
    assert!(app.job.is_none());
}
