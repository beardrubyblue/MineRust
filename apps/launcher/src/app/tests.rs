use super::*;
mod installed;
mod launch;
mod previews;
mod stability;
mod updates;
use futures_util::StreamExt;
use iced_runtime::core::{Event, Rectangle, clipboard, mouse, widget};
use iced_runtime::{Action, UserInterface, task, user_interface};

#[test]
fn window_uses_the_embedded_windows_icon() {
    assert!(view::window_icon().is_some());
}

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
    let _ = app.job(Job::Download(Target::Play), Task::none());
    let old_id = app.job_id;
    let _ = app.update(Message::Play);
    assert_eq!(app.job, Some(Job::Download(Target::Play)));
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::Installed(old_id, Ok(None)));
    assert!(app.job.is_none());
    assert!(app.error.is_none());
    app.plan_id = 2;
    let _ = app.update(Message::Prepared(1, Err("старый ответ".into())));
    assert!(app.error.is_none());
}

#[test]
fn file_check_supports_cancel_and_ignores_stale_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    let _ = app.job(Job::Inspect, Task::none());
    let id = app.job_id;
    let _ = app.update(Message::Play);
    let _ = app.update(Message::Installed(id, Ok(None)));
    assert_eq!(app.job, Some(Job::Inspect));
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::Inspected(id, Err("старый ответ".into())));
    assert!(app.job.is_none());
    assert!(app.error.is_none());
    let _ = app.job(Job::Inspect, Task::none());
    let info = download::Estimate {
        cached: 3,
        missing: 1,
        bytes: 42,
        disk_bytes: 4096,
        available: 10000,
    };
    let report = |files| readiness::Report {
        files,
        java: readiness::Java::Install,
        online: true,
    };
    let _ = app.update(Message::Inspected(app.job_id, Ok(report(info))));
    assert!(app.job.is_none());
    assert!(app.notice.as_deref().unwrap().contains("3/4"));
    assert!(app.notice.as_deref().unwrap().contains("42 Б"));
    let _ = app.job(Job::Inspect, Task::none());
    let _ = app.update(Message::Inspected(
        app.job_id,
        Ok(report(download::Estimate {
            available: 10,
            ..info
        })),
    ));
    assert!(app.error.as_deref().unwrap().contains("Недостаточно места"));
    assert!(app.job.is_none());
    assert!(!dir.path().join("settings.toml").exists());
}

#[test]
fn bytes_drive_progress_until_the_last_file_has_been_verified() {
    let stage = |received| download::Stage::Downloading {
        received,
        bytes: 1000,
        finished: 1,
        files: 2,
    };
    let job = Job::Download(Target::Play);
    let (progress, title) = view::install_status(job, stage(750));
    assert_eq!(progress, 0.75);
    assert!(title.contains("75%"));
    assert!(view::install_status(job, stage(1000)).0 < 1.);
    assert_eq!(view::install_status(job, download::Stage::Ready).0, 1.);
}

#[tokio::test]
async fn background_download_keeps_controls_across_tabs_but_locks_the_installation() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.loading = false;
    app.progress = Progress::single_file(100);
    let _ = app.job(Job::Download(Target::Play), Task::none());
    let id = app.job_id;
    let click = |app: &mut App, label: &str| {
        let [message] = click_label(app, Size::new(840., 540.), label)
            .try_into()
            .unwrap();
        app.update(message)
    };
    let _ = app.update(Message::Pause(id + 1, true));
    assert!(!app.progress.transfer().unwrap().paused);
    let _ = click(&mut app, "Пауза");
    let scan = click(&mut app, "Версии");
    run_task(&mut app, scan).await;
    assert_eq!(app.page, Page::Library);
    assert!(app.progress.transfer().unwrap().paused);
    let _ = click(&mut app, "Продолжить");
    assert!(!app.progress.transfer().unwrap().paused);
    let _ = click(&mut app, "Настройки");
    assert_eq!(app.page, Page::Settings);
    let prefs = app.prefs.clone();
    for msg in [
        Message::Memory(9),
        Message::Save(false),
        Message::Login,
        Message::Play,
        Message::ToggleVersions,
        Message::Select(example_releases()[0].clone()),
    ] {
        assert_eq!(app.update(msg).units(), 0);
    }
    assert!(app.picker.is_none() && app.draft == prefs && app.prefs == prefs);
    assert_eq!(app.job_id, id);
    let _ = click(&mut app, "Пауза");
    let _ = click(&mut app, "Отменить");
    assert!(app.job.is_none());
    let _ = app.update(Message::Installed(id, Ok(None)));
    assert!(app.job.is_none() && app.error.is_none());
}

#[derive(Default)]
struct Labels {
    text: Vec<(String, Rectangle)>,
    controls: std::collections::HashMap<widget::Id, Rectangle>,
}

impl Labels {
    fn bounds(&self, label: &str) -> Rectangle {
        self.text
            .iter()
            .find(|(text, _)| text == label)
            .map(|(_, bounds)| *bounds)
            .or_else(|| {
                self.controls
                    .get(&widget::Id::from(label.to_owned()))
                    .copied()
            })
            .unwrap_or_else(|| panic!("Label or control missing from the view: {label}"))
    }
}

impl widget::Operation for Labels {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn text(&mut self, _: Option<&widget::Id>, bounds: Rectangle, text: &str) {
        self.text.push((text.to_owned(), bounds));
    }

    fn container(&mut self, id: Option<&widget::Id>, bounds: Rectangle) {
        if let Some(id) = id {
            self.controls.insert(id.clone(), bounds);
        }
    }
}

fn layout<'a>(
    app: &'a App,
    size: Size,
    renderer: &mut iced::Renderer,
) -> (
    UserInterface<'a, Message, iced::Theme, iced::Renderer>,
    Labels,
) {
    let mut ui = UserInterface::build(app.view(), size, user_interface::Cache::new(), renderer);
    let mut labels = Labels::default();
    ui.operate(renderer, &mut labels);
    (ui, labels)
}

// Exercise the actual widget layout and event handler without opening a desktop window.
fn click_label(app: &App, size: Size, label: &str) -> Vec<Message> {
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let (mut ui, labels) = layout(app, size, &mut renderer);
    let bounds = labels.bounds(label);
    assert!(bounds.width > 0. && bounds.height > 0.);
    assert!(bounds.x >= 0. && bounds.x + bounds.width <= size.width);
    assert!(bounds.y >= 0. && bounds.y + bounds.height <= size.height);
    let mut messages = vec![];
    let _ = ui.update(
        &[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ],
        mouse::Cursor::Available(bounds.center()),
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    messages
}

fn example_releases() -> Vec<Release> {
    ["1.21.11", "1.21.1", "1.21", "1.20.1"]
        .into_iter()
        .map(|id| {
            serde_json::from_value(serde_json::json!({
                "id": id, "type": "release", "releaseTime": "2024-08-08T12:00:00Z",
                "url": "https://piston-meta.mojang.com/example", "sha1": "a".repeat(40)
            }))
            .unwrap()
        })
        .collect()
}

#[test]
fn keyboard_version_search_respects_exact_matches_and_empty_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.releases = example_releases();
    let _ = app.update(Message::ToggleVersions);
    let picker = app.picker.as_ref().unwrap();
    assert_eq!(
        picker.matches(&app.releases, &app.prefs.version)[0].id,
        "1.21.1"
    );
    let _ = app.update(Message::FilterVersions("1.21".into()));
    let _ = app.update(Message::MoveVersion(-1));
    assert_eq!(app.picker.as_ref().unwrap().cursor, 0);
    let _ = app.update(Message::MoveVersion(1));
    assert_eq!(app.picker.as_ref().unwrap().cursor, 1);
    let _ = app.update(Message::FilterVersions("9.99".into()));
    let _ = app.update(Message::MoveVersion(1));
    let _ = app.update(Message::ConfirmVersion);
    assert_eq!(app.picker.as_ref().unwrap().cursor, 0);
    assert_eq!(app.prefs.version, "1.21.1");
    assert!(!dir.path().join("settings.toml").exists());
    let _ = app.update(Message::FilterVersions(" 1.21 ".into()));
    let _ = app.update(Message::ConfirmVersion);
    assert!(app.picker.is_none());
    assert_eq!(app.prefs.version, "1.21");
    assert_eq!(Settings::load(dir.path()).unwrap().version, "1.21");
}

#[test]
fn profile_head_opens_the_account_without_a_header_name_or_stale_skin() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    let mut account = Account::fixture();
    account.skin = Some("current".to_owned());
    app.account = Some(Arc::new(account));
    let size = Size::new(840., 540.);
    let head = |texture: &str| {
        Message::Avatar(Some(avatar::Head {
            texture: texture.to_owned(),
            image: iced::widget::image::Handle::from_rgba(8, 8, vec![255; 256]),
        }))
    };
    let _ = app.update(head("previous"));
    assert!(app.avatar.is_none());
    let _ = app.update(head("current"));
    let _ = app.update(Message::Avatar(None));
    assert_eq!(app.avatar.as_ref().unwrap().texture, "current");
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let (_, labels) = layout(&app, size, &mut renderer);
    assert!(!labels.text.iter().any(|(s, _)| s == "test-player"));
    let [open] = click_label(&app, size, "profile-head").try_into().unwrap();
    let _ = app.update(open);
    assert_eq!(app.page, Page::Account);
    let (_, labels) = layout(&app, size, &mut renderer);
    labels.bounds("test-player");
}

#[test]
fn picker_captures_outside_clicks_and_selects_only_list_entries() {
    let size = Size::new(840., 540.);
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.releases = example_releases();
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let (_, before) = layout(&app, size, &mut renderer);
    let [open] = click_label(&app, size, "Версия игры").try_into().unwrap();
    let _ = app.update(open);
    assert!(app.picker.is_some());
    let (_, after) = layout(&app, size, &mut renderer);
    for label in ["Minecraft", "Java Edition", "Версия 1.21.1"] {
        assert_eq!(before.bounds(label), after.bounds(label));
    }
    let [dismiss] = click_label(&app, size, "Играть").try_into().unwrap();
    assert!(matches!(dismiss, Message::DismissVersions));
    let _ = app.update(dismiss);
    assert!(app.picker.is_none());
    assert!(!dir.path().join("settings.toml").exists());
    let _ = app.update(Message::ToggleVersions);
    let _ = app.update(Message::FilterVersions("1.20".into()));
    let [choose] = click_label(&app, size, "1.20.1").try_into().unwrap();
    assert!(matches!(choose, Message::Select(_)));
    let _ = app.update(choose);
    assert!(app.picker.is_none());
    assert_eq!(Settings::load(dir.path()).unwrap().version, "1.20.1");
}

#[test]
fn settings_cancel_discards_changes_and_save_persists_memory() {
    let size = Size::new(840., 540.);
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    let click = |app: &mut App, label| {
        let [message] = click_label(app, size, label).try_into().unwrap();
        let _ = app.update(message);
    };
    click(&mut app, "Настройки");
    assert_eq!(app.page, Page::Settings);
    let _ = app.update(Message::Memory(7));
    click(&mut app, "Менеджер Java");
    app.runtimes.stop();
    click(&mut app, "Java 21");
    let _ = app.update(Message::EditJava("example".into()));
    assert_eq!(app.draft.java_for(21), "example");
    click(&mut app, "Выбирать автоматически");
    assert!(app.draft.java_for(21).is_empty());
    click(&mut app, "Отмена");
    assert_eq!(app.page, Page::Home);
    assert_eq!(app.prefs.memory_gb, 4);
    assert!(!dir.path().join("settings.toml").exists());
    click(&mut app, "Память");
    let _ = app.update(Message::Memory(6));
    click(&mut app, "Сохранить");
    assert_eq!(app.page, Page::Home);
    assert_eq!(Settings::load(dir.path()).unwrap().memory_gb, 6);
}

pub(super) async fn run_task(app: &mut App, mut task: Task<Message>) {
    while let Some(mut actions) = task::into_stream(task) {
        let Some(Action::Output(message)) = actions.next().await else {
            panic!("Expected an application message");
        };
        assert!(actions.next().await.is_none());
        task = app.update(message);
        assert!(app.error.is_none(), "{:?}", app.error);
    }
}

#[tokio::test]
#[ignore = "Fetches Mojang manifests for a headless check of the launcher window"]
async fn check_files_from_library_without_an_account() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Тест лаунчера");
    let mut app = App::new(root.clone(), download::client().unwrap());
    app.prefs.client_id.clear();
    let label = "check-selected";
    let small = Size::new(840., 540.);
    let scan = app.update(Message::Go(Page::Library));
    run_task(&mut app, scan).await;
    assert!(click_label(&app, small, label).is_empty());
    let load = app.load();
    run_task(&mut app, load).await;
    assert_eq!(app.selected().unwrap().id, "1.21.1");
    let files = app.plan.as_ref().unwrap().files.len();
    assert!(files > 0);
    for size in [small, Size::new(1040., 654.)] {
        let [message] = click_label(&app, size, label).try_into().unwrap();
        assert!(matches!(message, Message::Inspect));
        let check = app.update(message);
        assert_eq!(app.job, Some(Job::Inspect));
        assert!(matches!(
            click_label(&app, size, "Отменить").as_slice(),
            [Message::Cancel]
        ));
        run_task(&mut app, check).await;
        assert!(app.job.is_none());
        let info = app.library.checks[&app.prefs.version];
        assert_eq!((info.missing, info.cached), (files, 0));
        let notice = app.notice.as_deref().unwrap();
        assert!(notice.contains(&format!("0/{files}")));
        assert!(click_label(&app, size, notice).is_empty());
        assert!(app.account.is_none());
        assert!(!root.exists());
    }

    // Two Play messages can be queued before iced redraws the button.
    // Leave the first login task unpolled so no browser or key store is opened.
    let _ = app.update(Message::Go(Page::Home));
    app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
    let [play] = click_label(&app, small, "Играть").try_into().unwrap();
    let login = app.update(play.clone());
    assert_eq!(app.job, Some(Job::Login));
    let id = app.job_id;
    assert_eq!(app.update(play).units(), 0);
    assert_eq!(app.job_id, id);
    let [cancel] = click_label(&app, small, "Отменить").try_into().unwrap();
    let _ = app.update(cancel);
    assert!(app.job.is_none());
    drop(login);

    app.job = Some(Job::Game);
    assert!(click_label(&app, small, "Игра запущена").is_empty());
    assert_eq!(app.update(Message::Play).units(), 0);
    assert_eq!(app.job, Some(Job::Game));
    let _ = app.update(Message::Exited(app.job_id, Ok(())));
    assert!(matches!(
        click_label(&app, small, "Играть").as_slice(),
        [Message::Play]
    ));
}

#[tokio::test]
#[ignore = "Checks release switching against Mojang manifests without starting the game"]
async fn switching_releases_keeps_settings_and_separate_save_directories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let new_app = || App::new(root.into(), download::client().unwrap());
    let select = |app: &mut App, id: &str| {
        let release = app.releases.iter().find(|r| r.id == id).unwrap().clone();
        app.update(Message::Select(release))
    };
    let mut app = new_app();
    let load = app.load();
    run_task(&mut app, load).await;
    let first = app.plan.clone().unwrap();
    assert_eq!(first.version.id, "1.21.1");
    assert_eq!(first.version.java_version.major_version, 21);
    let saves = first.game_dir.join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("marker"), b"1.21.1").unwrap();

    let change = select(&mut app, "1.20.1");
    run_task(&mut app, change).await;
    let second = app.plan.clone().unwrap();
    assert_eq!(second.version.java_version.major_version, 17);
    assert_ne!(first.java, second.java);
    assert_ne!(first.game_dir, second.game_dir);
    assert_eq!(first.assets_dir, second.assets_dir);
    assert!(!second.game_dir.join("saves/marker").exists());
    drop(app);

    let mut restarted = new_app();
    let load = restarted.load();
    run_task(&mut restarted, load).await;
    assert_eq!(restarted.selected().unwrap().id, "1.20.1");
    assert_eq!(restarted.plan.as_ref().unwrap().game_dir, second.game_dir);
    let restore = select(&mut restarted, "1.21.1");
    run_task(&mut restarted, restore).await;
    let restored = &restarted.plan.as_ref().unwrap().game_dir;
    assert_eq!(restored, &first.game_dir);
    assert_eq!(
        std::fs::read(restored.join("saves/marker")).unwrap(),
        b"1.21.1"
    );
}
