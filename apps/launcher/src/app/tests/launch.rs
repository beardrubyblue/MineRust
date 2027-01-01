use super::*;
use crate::installations::{self, tests::plan as sample_plan};
use game::Failure;

const ID: &str = "1.21.1";

#[test]
fn legacy_path_without_a_major_is_scoped_when_the_game_requirements_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let plan = app.plan.take().unwrap();
    let legacy = dir
        .path()
        .join("missing/bin/java.exe")
        .display()
        .to_string();
    app.prefs.java_path = legacy.clone();
    app.draft = app.prefs.clone();
    let _ = app.update(Message::Prepared(app.plan_id, Ok(plan)));
    assert_eq!(app.prefs.java_for(21), legacy);
    assert!(app.prefs.java_for(17).is_empty());
    assert_eq!(app.draft, app.prefs);
    app.draft.set_java(17, String::new());
    assert_eq!(app.draft.java_for(21), legacy);
}

#[test]
fn java_choices_survive_switching_restarts_and_resetting_only_one_major() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let path = |major| dir.path().join(format!("jdk-{major}/bin/java.exe"));
    for major in [17, 21] {
        std::fs::create_dir_all(path(major).parent().unwrap()).unwrap();
        std::fs::write(path(major), b"test marker").unwrap();
    }
    let mut previous = Settings {
        java_path: path(21).display().to_string(),
        java_major: Some(21),
        ..Settings::default()
    };
    previous.validate().unwrap();
    app.prefs = previous.clone();
    let _ = app.update(Message::Go(Page::Settings));
    app.section = Section::Java;
    let size = Size::new(840., 540.);
    let [edit] = click_label(&app, size, "Java 17").try_into().unwrap();
    let _ = app.update(edit);
    let _ = app.update(Message::EditJava(path(17).display().to_string()));
    assert_eq!(app.java_path(), path(17).to_string_lossy());
    assert_eq!(app.prefs, previous);
    let _ = app.update(Message::Save(false));
    assert!(app.error.is_none(), "{:?}", app.error);
    assert!(app.plan.is_some() && !app.loading);
    let mut restored = Settings::load(dir.path()).unwrap();
    assert_eq!(restored.java_for(21), path(21).to_string_lossy());
    assert_eq!(restored.java_for(17), path(17).to_string_lossy());
    assert!(restored.java_for(25).is_empty());
    restored.set_java(17, String::new());
    restored.save(dir.path()).unwrap();
    let prefs = Settings::load(dir.path()).unwrap();
    assert!(prefs.java_for(17).is_empty());
    assert_eq!(prefs.java_for(21), path(21).to_string_lossy());
}

fn sample(root: &std::path::Path) -> App {
    let mut app = App::new(root.into(), download::client().unwrap());
    app.loading = false;
    app.account = Some(Arc::new(Account::fixture()));
    app.plan = Some(Arc::new(sample_plan(root, ID)));
    app.journal.enable(root);
    app
}

#[test]
fn window_actions_follow_process_events_and_restore_after_failure() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    let window = window::Id::unique();
    let _ = app.update(Message::WindowReady(window));
    app.prefs.minimize_on_launch = true;
    app.prefs.restore_on_exit = false;
    app.job = Some(Job::Starting);
    app.job_id = 5;
    assert_eq!(app.update(Message::Spawned(4)).units(), 0);
    assert!(app.minimized.is_none());
    assert_eq!(app.update(Message::Spawned(5)).units(), 0);
    assert_eq!(app.job, Some(Job::Starting));
    assert!(app.minimized.is_none());
    assert_eq!(
        app.update(Message::LaunchProgress(4, game::Event::Ready))
            .units(),
        0
    );
    let _ = app.update(Message::LaunchProgress(5, game::Event::Ready));
    assert!(app.pending_hide.is_some());
    assert_eq!(app.update(Message::HideAfterFrame(4)).units(), 0);
    assert!(app.update(Message::HideAfterFrame(5)).units() > 0);
    assert_eq!(app.update(Message::HideAfterFrame(5)).units(), 0);
    assert_eq!(app.minimized, Some(window));
    assert_eq!(app.update(Message::Exited(5, Ok(()))).units(), 0);
    assert!(app.minimized.is_none());
    app.job = Some(Job::Starting);
    assert!(app.update(Message::Exited(5, Err(Failure::Spawn))).units() > 0);
    assert!(app.error.is_some());
}

#[cfg(windows)]
#[test]
fn hiding_in_the_tray_preserves_an_active_transfer() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    app.prefs.close_to_tray = true;
    let _ = app.job(Job::Download(Target::Install), Task::none());
    let id = app.job_id;
    let window = window::Id::unique();
    assert!(app.update(Message::CloseRequested(window)).units() > 0);
    assert_eq!(app.job_id, id);
    assert!(app.abort.is_some());
    assert_eq!(app.minimized, Some(window));
}

#[test]
fn choosing_an_external_runtime_is_explicit_and_scoped_to_its_major() {
    use crate::java::{Origin, Runtime};
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let size = Size::new(1040., 654.);
    for label in ["Настройки", "Менеджер Java"] {
        let [open] = click_label(&app, size, label).try_into().unwrap();
        let _ = app.update(open);
    }
    assert_eq!(app.section, Section::Java);
    app.runtimes.stop();
    let path = dir.path().join("PrismLauncher/java/bin/java.exe");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "test marker").unwrap();
    app.runtimes.rows.push(Runtime {
        exe: path.clone(),
        version: "21.0.13".into(),
        major: 21,
        arch: "x64",
        origin: Origin::External,
    });
    assert!(app.draft.java_path.is_empty());
    let [select] = click_label(&app, size, "Выбрать").try_into().unwrap();
    let _ = app.update(select);
    assert!(app.prefs.java_path.is_empty());
    assert!(app.draft.java_for(17).is_empty());
    assert_eq!(app.draft.java_for(21), path.to_string_lossy());
    assert!(matches!(
        click_label(&app, size, "Проверить Java").as_slice(),
        [Message::ProbeJava]
    ));
    let task = app.update(Message::ProbeJava);
    assert_eq!(app.job, Some(Job::Probe));
    let id = app.job_id;
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::Probed(id, Ok(path.clone())));
    assert!(app.verified_java.is_none());
    drop(task);
    let _ = app.update(Message::Save(false));
    assert!(app.error.is_none());
    assert_eq!(
        Settings::load(dir.path()).unwrap().java_for(21),
        path.to_string_lossy()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "test marker");
    app.plan = Some(Arc::new(sample_plan(dir.path(), "1.20.1")));
    assert!(app.select_java(path).is_err());
}

#[tokio::test]
async fn local_scan_does_not_depend_on_the_catalog_and_can_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.loading = false;
    let job = app.update(Message::Section(Section::Java));
    drive(&mut app, job).await;
    assert!(!app.loading && app.runtimes.status.is_some() && app.plan.is_none());
    let [scan] = click_label(&app, Size::new(840., 540.), "Поиск на ПК")
        .try_into()
        .unwrap();
    let _task = app.update(scan);
    assert!(app.runtimes.full);
    let [stop] = click_label(&app, Size::new(840., 540.), "Остановить")
        .try_into()
        .unwrap();
    let _ = app.update(stop);
    assert!(app.runtimes.search.is_none());
    let _ = app.update(Message::JavaScanned(2, true));
    assert_eq!(app.runtimes.status.as_deref(), Some("Поиск остановлен"));
    assert!(app.prefs.java_path.is_empty() && app.draft.java_path.is_empty());
    assert!(!dir.path().join("settings.toml").exists());
}

#[test]
fn java_details_open_without_changing_the_selection_or_starting_an_install() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    app.page = Page::Settings;
    app.section = Section::Java;
    let click = |app: &mut App, label| {
        let [message] = click_label(app, Size::new(840., 540.), label)
            .try_into()
            .unwrap();
        let _ = app.update(message);
    };
    click(&mut app, "Указать путь");
    assert!(app.runtimes.edit_path);
    click(&mut app, "Скрыть путь");
    assert!(!app.runtimes.edit_path);
    click(&mut app, "Java от Mojang");
    assert!(app.runtimes.show_downloads);
    for (major, title) in [(17, "Установить Java 17"), (21, "Установить Java 21")]
    {
        assert!(
            matches!(click_label(&app, Size::new(1040.,654.), title).as_slice(),
            [Message::ManageJava(v)] if *v == major)
        );
    }
    click(&mut app, "Java от Mojang");
    assert!(!app.runtimes.show_downloads);
    assert_eq!(app.draft, app.prefs);
    assert!(app.job.is_none());
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Checks official Java 17 and repair in a disposable MineRust profile"]
async fn manager_installs_and_repairs_other_major_without_changing_selection() {
    let root = tempfile::tempdir().unwrap();
    let mut app = sample(root.path());
    app.account = None;
    app.releases = catalog::releases(&app.http).await.unwrap();
    app.page = Page::Settings;
    app.section = Section::Java;
    let prefs = app.prefs.clone();
    let task = app.update(Message::ManageJava(17));
    assert_eq!(app.runtimes.installing, Some(17));
    drive(&mut app, task).await;
    assert!(app.error.is_none(), "{:?}", app.error);
    let exe = app.verified_java.clone().unwrap();
    assert!(exe.starts_with(root.path().join("runtime")));
    assert!(
        app.runtimes
            .rows
            .iter()
            .any(|r| r.major == 17 && r.origin == crate::java::Origin::Managed)
    );
    std::fs::write(&exe, "broken").unwrap();
    let task = app.update(Message::ManageJava(17));
    drive(&mut app, task).await;
    assert!(app.error.is_none(), "{:?}", app.error);
    game::probe_java(&exe, 17).await.unwrap();
    assert!(app.job.is_none() && app.runtimes.installing.is_none());
    assert_eq!(app.prefs, prefs);
    assert_eq!(app.required_java(), Some(21));
    assert!(!root.path().join("versions").exists());
    // A second disposable profile treats this runtime as an external Java.
    // Verify the explicit offline button without executing anyone's real JDK.
    let second = tempfile::tempdir().unwrap();
    let mut offline = App::new(second.path().into(), download::client().unwrap());
    offline.loading = false;
    offline.page = Page::Settings;
    offline.section = Section::Java;
    let mut runtime = app
        .runtimes
        .rows
        .iter()
        .find(|r| r.major == 17 && r.origin == crate::java::Origin::Managed)
        .unwrap()
        .clone();
    runtime.origin = crate::java::Origin::External;
    let path = runtime.exe.clone();
    offline.runtimes.rows.push(runtime);
    offline.select_java(path.clone()).unwrap();
    let [check] = click_label(&offline, Size::new(840., 540.), "Проверить Java")
        .try_into()
        .unwrap();
    let task = offline.update(check);
    drive(&mut offline, task).await;
    assert!(offline.error.is_none(), "{:?}", offline.error);
    assert_eq!(offline.verified_java, Some(path));
    assert!(offline.prefs.java_path.is_empty());
}

fn finishing_download(root: &std::path::Path) -> App {
    let mut app = sample(root);
    app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
    app.account = Some(Arc::new(Account::expiring_fixture()));
    let lease = Arc::new(Lease::install(root, ID).unwrap());
    let _ = app.job(Job::Download(Target::Play), Task::none());
    // Drop the task without running a real account operation.
    let _ = app.update(Message::Installed(app.job_id, Ok(Some(lease))));
    assert_eq!(app.job, Some(Job::Restore));
    assert!(Lease::install(root, ID).is_err());
    app
}

#[test]
fn automatic_java_settings_offer_a_check_for_system_and_installed_runtimes() {
    use crate::java::Source;
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    app.releases = example_releases();
    let _ = app.update(Message::Go(Page::Settings));
    app.section = Section::Java;
    let size = Size::new(840., 540.);
    for (source, label) in [
        (
            Source::Managed {
                present: false,
                other: vec![17],
            },
            "Установить Java",
        ),
        (
            Source::Managed {
                present: true,
                other: vec![],
            },
            "Проверить Java",
        ),
        (Source::System("21.0.13".into()), "Проверить Java"),
    ] {
        Arc::get_mut(app.plan.as_mut().unwrap())
            .unwrap()
            .java_source = source;
        assert!(matches!(
            click_label(&app, size, label).as_slice(),
            [Message::InstallJava]
        ));
    }
    let [msg] = click_label(&app, size, "Быстрый поиск").try_into().unwrap();
    assert!(matches!(msg, Message::RescanJava));
    let _ = app.update(msg);
    assert!(app.loading && app.plan.is_none() && app.fallback.is_some());
    assert!(app.prefs.java_path.is_empty());
}

#[test]
fn expired_session_refreshes_once_and_continues_directly_to_launch() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = finishing_download(dir.path());
    let id = app.job_id;
    let login = Message::SignedIn(id, Ok(Some(Arc::new(Account::fixture()))));
    let launch = app.update(login.clone());
    assert_eq!(app.job, Some(Job::Starting));
    assert_eq!(app.update(login).units(), 0);
    assert!(Lease::install(dir.path(), ID).is_err());
    drop(launch);
    assert!(Lease::install(dir.path(), ID).is_ok());
}

#[test]
fn cancelled_login_or_invalid_session_never_leaks_a_lock_or_starts_the_game() {
    let mut other = Account::fixture();
    other.uuid = "different-user".into();
    for reply in [
        Ok(None),
        Err(anyhow::anyhow!("Ошибка обновления").into()),
        Ok(Some(Arc::new(other))),
        Ok(Some(Arc::new(Account::expiring_fixture()))),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = finishing_download(dir.path());
        assert_eq!(app.update(Message::SignedIn(app.job_id, reply)).units(), 0);
        assert!(app.job.is_none() && app.error.is_some());
        assert!(Lease::install(dir.path(), ID).is_ok());
    }
    let dir = tempfile::tempdir().unwrap();
    let mut app = finishing_download(dir.path());
    let old = app.job_id;
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::LoginStep(old, auth::Step::Profile));
    let _ = app.update(Message::SignedIn(
        old,
        Ok(Some(Arc::new(Account::fixture()))),
    ));
    assert!(app.job.is_none());
    assert!(Lease::install(dir.path(), ID).is_ok());
    assert_eq!(app.login.step, auth::Step::Refresh);
}

#[test]
fn missing_saved_session_cannot_switch_the_player_during_automatic_launch() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
    app.account = Some(Arc::new(Account::expiring_fixture()));
    let _ = app.update(Message::Play);
    assert_eq!(app.job, Some(Job::Restore));
    let _ = app.update(Message::SignedIn(app.job_id, Ok(None)));
    assert_eq!(app.job, Some(Job::Login));
    let mut other = Account::fixture();
    other.uuid = "another-profile".into();
    let _ = app.update(Message::SignedIn(app.job_id, Ok(Some(Arc::new(other)))));
    assert!(app.job.is_none() && app.error.as_deref().unwrap().contains("Профиль"));
}

#[test]
fn service_failure_reports_its_stage_and_allows_explicit_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = finishing_download(dir.path());
    let _ = app.update(Message::LoginStep(app.job_id, auth::Step::Minecraft));
    let _ = app.update(Message::SignedIn(
        app.job_id,
        Err(anyhow::anyhow!("HTTP 403").into()),
    ));
    assert!(app.error.as_deref().unwrap().contains("шаг 4 из 6"));
    assert!(app.journal.report().contains("Minecraft Services"));
    assert!(!app.journal.report().contains("test-access-marker"));
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Войти заново").as_slice(),
        [Message::RetryLogin(id)] if *id == app.job_id
    ));
    assert!(app.account.is_none());
}

fn failed_restore(app: &mut App) -> Message {
    let failure = anyhow::Error::new(auth::Temporary("Нет связи".into()));
    let _ = app.update(Message::SignedIn(app.job_id, Err(failure.into())));
    let [retry] = click_label(app, Size::new(840., 540.), "Повторить вход")
        .try_into()
        .unwrap();
    retry
}

#[test]
fn retry_recovers_install_or_play_only_once_for_the_same_profile() {
    for (message, target) in [
        (Message::Play, Target::Play),
        (Message::InstallVersion, Target::Install),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = sample(dir.path());
        app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
        app.account = Some(Arc::new(Account::expiring_fixture()));
        let _ = app.update(message);
        let retry = failed_restore(&mut app);
        let _ = app.update(retry.clone());
        assert_eq!(app.job, Some(Job::Restore));
        let id = app.job_id;
        let _ = app.update(retry);
        assert_eq!(app.job_id, id);
        let _ = app.update(Message::SignedIn(
            id,
            Ok(Some(Arc::new(Account::fixture()))),
        ));
        assert_eq!(app.job, Some(Job::Download(target)));
        assert!(app.login.retry.is_none());
    }
}

#[test]
fn play_after_an_interrupted_startup_first_retries_the_saved_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    app.prefs.client_id = "00000000-0000-4000-8000-000000000001".into();
    app.account = None;
    let _ = app.sign_in(false, None);
    let _ = failed_restore(&mut app);
    let _ = app.update(Message::Play);
    assert_eq!(app.job, Some(Job::Restore));
    let _ = app.update(Message::SignedIn(
        app.job_id,
        Ok(Some(Arc::new(Account::fixture()))),
    ));
    assert_eq!(app.job, Some(Job::Download(Target::Play)));
}

#[test]
fn failed_refresh_releases_files_and_changed_profile_stops_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = finishing_download(dir.path());
    let retry = failed_restore(&mut app);
    assert!(Lease::install(dir.path(), ID).is_ok());
    let _ = app.update(retry);
    let _ = app.update(Message::SignedIn(app.job_id, Ok(None)));
    assert_eq!(app.job, Some(Job::Login));
    let mut other = Account::fixture();
    other.uuid = "another-player".into();
    let _ = app.update(Message::SignedIn(app.job_id, Ok(Some(Arc::new(other)))));
    assert!(app.job.is_none() && app.error.as_deref().unwrap().contains("Профиль"));
    assert!(app.login.retry.is_none());
}

#[test]
fn retry_never_launches_after_cancellation_plan_change_or_unrelated_login() {
    for case in ["cancel", "plan", "header", "navigate"] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = finishing_download(dir.path());
        let retry = failed_restore(&mut app);
        if case == "plan" {
            app.plan_id += 1;
        }
        if case == "navigate" {
            let _ = app.update(Message::Go(Page::Library));
            let _ = app.update(retry);
            assert!(app.job.is_none());
            continue;
        }
        let _ = app.update(if case == "header" {
            Message::Login
        } else {
            retry
        });
        let id = app.job_id;
        if case == "cancel" {
            let _ = app.update(Message::Cancel);
        }
        let _ = app.update(Message::SignedIn(
            id,
            Ok(Some(Arc::new(Account::fixture()))),
        ));
        assert!(app.job.is_none() && app.login.after.is_none());
        assert_eq!(app.account.is_none(), case == "cancel");
    }
}

pub(super) async fn drive(app: &mut App, job: Task<Message>) {
    let mut tasks = vec![job];
    while let Some(task) = tasks.pop() {
        let Some(mut actions) = task::into_stream(task) else {
            continue;
        };
        while let Some(action) = actions.next().await {
            if let Action::Output(message) = action {
                tasks.push(app.update(message));
            }
        }
    }
}

#[tokio::test]
async fn bad_custom_java_stops_before_client_download_and_releases_the_lease() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    for click in [Message::InstallVersion, Message::Play] {
        let job = app.update(click);
        drive(&mut app, job).await;
        assert_eq!(
            app.error.as_deref(),
            Some(Failure::JavaMissing.to_string().as_str())
        );
        assert!(app.job.is_none());
        assert!(app.library.entries.is_empty());
        assert!(!temp.path().join("versions/1.21.1/client.jar").exists());
        assert!(Lease::install(temp.path(), ID).is_ok());
    }
    let report = app.journal.report();
    assert!(report.contains("Java не найдена"));
    assert!(!report.contains("Процесс игры запущен"));
    assert!(!report.contains("test-access-marker"));
    assert_eq!(
        std::fs::read_to_string(app.journal.file().unwrap()).unwrap(),
        report
    );
    let [msg] = click_label(&app, Size::new(840., 540.), "Журнал")
        .try_into()
        .unwrap();
    let _ = app.update(msg);
    assert!(app.journal_open);
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Копировать").as_slice(),
        [Message::CopyJournal]
    ));
    let _ = app.update(Message::ToggleJournal);
    assert!(!app.journal_open && app.error.is_some());
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "К настройкам").as_slice(),
        [Message::Section(Section::Java)]
    ));
}

#[test]
fn install_issues_are_actionable_without_recording_the_error_chain() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    for (problem, expected) in [
        (download::Problem::Http(429), "HTTP 429"),
        (download::Problem::Checksum, "контрольная сумма"),
        (
            download::Problem::Space {
                required: 4096,
                free: 1024,
            },
            "3,0 КиБ",
        ),
        (download::Problem::Busy, "Файл занят"),
    ] {
        let error = anyhow::Error::new(problem).context("private-file --accessToken");
        app.install_failed(&error, "Ошибка установки");
        let message = app.error.as_deref().unwrap();
        assert!(message.contains(expected));
        assert!(!message.contains("private-file"));
        assert!(app.journal.report().contains(expected));
    }
    let log = std::fs::read_to_string(app.journal.file().unwrap()).unwrap();
    assert!(!log.contains("private-file") && !log.contains("--accessToken"));
}

#[tokio::test]
async fn journal_copies_whitelisted_diagnostics_and_refreshes_disk_usage() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("private-path");
    let world = root.join("versions/1.21.1/game/saves/private-name");
    std::fs::create_dir_all(&world).unwrap();
    std::fs::write(world.join("level.dat"), [0; 31]).unwrap();
    let mut app = sample(&root);
    app.prefs.client_id = "private-client".into();
    app.prefs.set_java(21, "private-java".into());
    app.error = Some("private-error --accessToken".into());
    std::fs::write(app.journal.file().unwrap(), b"private-raw-log").unwrap();
    app.journal.info("Проверка файлов");
    let measure = app.update(Message::ToggleJournal);
    assert!(app.journal_open && app.measuring);
    drive(&mut app, measure).await;
    assert!(app.usage.is_some() && !app.measuring);
    let report = app.diagnostic_report();
    for expected in [
        env!("CARGO_PKG_VERSION"),
        "Minecraft 1.21.1",
        "Java 21",
        "Миры 31 Б",
        "Проверка файлов",
    ] {
        assert!(report.contains(expected), "{expected}");
    }
    for forbidden in [
        "private-",
        "test-access-marker",
        "--accessToken",
        "level.dat",
    ] {
        assert!(!report.contains(forbidden));
    }
    let _ = app.update(Message::ToggleJournal);
    std::fs::write(world.join("level.dat"), [0; 93]).unwrap();
    let measure = app.update(Message::ToggleJournal);
    drive(&mut app, measure).await;
    assert!(app.diagnostic_report().contains("Миры 93 Б"));
    assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), [0; 93]);
}

#[tokio::test]
async fn closing_during_preparation_ignores_a_queued_successful_download() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    let prepare = app.update(Message::Play);
    let id = app.job_id;
    let result = Message::Installed(
        id,
        Ok(Some(Arc::new(Lease::install(temp.path(), ID).unwrap()))),
    );
    let _ = app.update(Message::CloseRequested(window::Id::unique()));
    assert_eq!(app.update(result).units(), 0);
    assert!(app.job.is_none());
    assert!(app.minimized.is_none());
    assert!(Lease::install(temp.path(), ID).is_ok());
    drop(prepare);
}

#[tokio::test]
async fn spawn_failure_is_never_presented_as_running() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    let lease = Arc::new(Lease::install(temp.path(), ID).unwrap());
    let job = app.start(lease, |_| async { Err(Failure::Spawn) });
    assert_eq!(app.job, Some(Job::Starting));
    assert_eq!(app.update(Message::Play).units(), 0);
    assert!(Lease::install(temp.path(), ID).is_err());
    let _ = app.update(Message::Spawned(app.job_id - 1));
    let _ = app.update(Message::Exited(app.job_id - 1, Ok(())));
    assert_eq!(app.job, Some(Job::Starting));
    drive(&mut app, job).await;
    assert!(app.job.is_none());
    assert_eq!(app.error.unwrap(), Failure::Spawn.to_string());
    assert!(!app.journal.report().contains("Процесс игры запущен"));
    assert!(Lease::install(temp.path(), ID).is_ok());
}

#[tokio::test]
async fn running_child_blocks_duplicate_play_and_removal_and_window_close_minimizes() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    installations::tests::fixture(temp.path(), ID, 3);
    let entry = installations::scan(temp.path()).unwrap().remove(0);
    let lease = Arc::new(Lease::install(temp.path(), ID).unwrap());
    let job = app.start(lease, |_| async {
        let mut cmd = tokio::process::Command::new(std::env::current_exe().unwrap());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        cmd.arg("--list")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|_| Failure::Spawn)
    });
    let mut stream = task::into_stream(job).unwrap();
    let Some(Action::Output(first @ Message::Spawned(_))) = stream.next().await else {
        panic!("Missing spawn event")
    };
    let _ = app.update(first);
    assert_eq!(app.job, Some(Job::Starting));
    assert!(installations::uninstall(temp.path(), &entry).is_err());
    assert_eq!(app.update(Message::Play).units(), 0);
    assert_eq!(app.update(Message::InstallVersion).units(), 0);
    let _ = app.update(Message::Cancel);
    assert_eq!(app.job, Some(Job::Starting));
    let id = window::Id::unique();
    let _ = app.update(Message::CloseRequested(id));
    assert_eq!(app.minimized, Some(id));
    let _ = app.update(Message::ToggleJournal);
    assert!(app.journal_open);
    let Some(Action::Output(exit @ Message::Exited(_, Ok(())))) = stream.next().await else {
        panic!("Missing exit event")
    };
    let _ = app.update(exit);
    assert!(app.minimized.is_none());
    assert!(app.job.is_none());
    assert!(app.journal.report().contains("Игра закрыта штатно"));
    assert!(Lease::install(temp.path(), ID).is_ok());
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Downloads a real Mojang Java runtime to a temporary directory"]
async fn install_and_verify_java() {
    use crate::{catalog, download};
    let http = download::client().unwrap();
    let root = tempfile::Builder::new()
        .prefix("MineRust проверка Java ")
        .tempdir()
        .unwrap();
    let releases = catalog::releases(&http).await.unwrap();
    let release = releases.iter().find(|r| r.id == "1.21.1").unwrap();
    // Always use the isolated runtime, even on a developer PC with a system JDK.
    let catalog = catalog::Catalog::new(&http, root.path());
    let plan = catalog
        .prepare_with_java(release, &Settings::default(), false)
        .await
        .unwrap();
    let runtime = &plan.files[..plan.runtime_count];
    assert!(!runtime.is_empty());
    download::install(&http, root.path(), runtime, Default::default())
        .await
        .unwrap();
    game::check_java(&plan).await.unwrap();
    let found = crate::java::select([plan.java.clone()], 21);
    assert!(
        found.selected.is_some(),
        "A complete x64 JDK must be recognized"
    );
    let selected = Settings {
        java_path: plan.java.to_string_lossy().to_string(),
        java_major: Some(21),
        ..Default::default()
    };
    let again = catalog.prepare(release, &selected).await.unwrap();
    assert_eq!(again.runtime_count, runtime.len());
    assert!(matches!(
        again.java_source,
        crate::java::Source::Managed { present: true, .. }
    ));
    let cached = download::inspect(root.path(), runtime, Default::default())
        .await
        .unwrap();
    assert_eq!((cached.missing, cached.bytes), (0, 0));
    tokio::fs::write(&plan.java, b"corrupt").await.unwrap();
    let repair = download::inspect(root.path(), runtime, Default::default())
        .await
        .unwrap();
    assert_eq!(repair.missing, 1);
    assert_eq!(
        repair.bytes,
        runtime
            .iter()
            .find(|f| f.path == plan.java)
            .unwrap()
            .source
            .size
    );
    // Resume a pending repair through the UI. Only the broken runtime file
    // needs a GET. The synthetic client must pass verification from disk.
    let mut app = sample(root.path());
    let mut probe = sample_plan(root.path(), ID);
    probe.java = plan.java.clone();
    probe.runtime_count = runtime.len();
    let mut files = plan.files;
    files.truncate(probe.runtime_count);
    let client = &probe.files[0].path;
    std::fs::create_dir_all(client.parent().unwrap()).unwrap();
    std::fs::write(client, b"abc").unwrap();
    files.append(&mut probe.files);
    probe.files = files;
    probe.version.main_class = "minerust.MissingTestClass".into();
    probe.version.arguments.jvm = vec![serde_json::json!("-version")];
    probe.version.arguments.game = vec![serde_json::json!("${auth_access_token}")];
    Lease::install(root.path(), ID)
        .unwrap()
        .begin(&probe)
        .unwrap();
    app.plan = Some(Arc::new(probe));
    app.prefs.memory_gb = 1;
    let open = app.update(Message::Go(Page::Library));
    drive(&mut app, open).await;
    let [resume] = click_label(&app, Size::new(840., 540.), "Продолжить")
        .try_into()
        .unwrap();
    let repair = app.update(resume);
    drive(&mut app, repair).await;
    assert!(app.error.is_none(), "{:?}", app.error);
    assert!(app.job.is_none());
    assert_eq!(
        app.library.entries[0].state,
        installations::State::Installed
    );
    assert!(!app.journal.report().contains("Процесс игры запущен"));
    game::check_java(app.plan.as_ref().unwrap()).await.unwrap();
    let _ = app.update(Message::Go(Page::Home));
    let play = app.update(Message::Play);
    drive(&mut app, play).await;
    assert!(app.job.is_none());
    assert!(app.error.is_none(), "{:?}", app.error);
    assert_eq!(app.notice.as_deref(), Some("Игра закрыта"));
    assert!(app.journal.report().contains("Процесс игры запущен"));
    assert_eq!(app.library.entries.len(), 1);
    let mut probe = Arc::try_unwrap(app.plan.take().unwrap()).unwrap();
    probe.version.arguments.jvm.clear();
    app.plan = Some(Arc::new(probe));
    let play = app.update(Message::Play);
    drive(&mut app, play).await;
    assert!(app.job.is_none());
    assert!(
        app.error.as_deref().is_some_and(|e| e.contains("кодом 1")),
        "{:?}",
        app.error
    );
    let report = app.journal.report();
    assert!(report.contains("библиотек"), "{report}");
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "К версиям").as_slice(),
        [Message::Go(Page::Library)]
    ));
    assert!(!report.contains("test-access-marker") && !report.contains("MissingTestClass"));
    assert!(!report.contains(&*root.path().to_string_lossy()));
    assert!(Lease::install(root.path(), ID).is_ok());
}

#[test]
fn ready_releases_plan_and_exit_rebuilds_only_for_the_active_launch() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    app.releases = example_releases();
    let plan = Arc::downgrade(app.plan.as_ref().unwrap());
    app.job = Some(Job::Starting);
    app.job_id = 9;
    let _ = app.update(Message::LaunchProgress(9, game::Event::Ready));
    assert!(plan.upgrade().is_none());
    assert_eq!(app.job, Some(Job::Game));
    assert!(!app.loading);
    assert_eq!(app.update(Message::Exited(8, Ok(()))).units(), 0);
    assert!(app.update(Message::Exited(9, Ok(()))).units() > 0);
    assert!(app.loading);
    assert!(app.job.is_none());
    let _ = app.update(Message::Prepared(
        app.plan_id,
        Ok(Arc::new(sample_plan(dir.path(), ID))),
    ));
    assert_eq!(app.plan.as_ref().unwrap().version.id, ID);
    assert!(app.error.is_none());
}

#[test]
fn slow_start_reveals_controls_and_late_clicks_cannot_stop_a_running_game() {
    use crate::app::launch::{Choice, Prompt};
    let temp = tempfile::tempdir().unwrap();
    let mut app = sample(temp.path());
    let lease = Arc::new(Lease::install(temp.path(), ID).unwrap());
    let _task = app.start(lease, |_| async { Err(Failure::Spawn) });
    let id = app.job_id;
    app.minimized = Some(window::Id::unique());
    assert!(
        app.update(Message::LaunchProgress(id, game::Event::Slow))
            .units()
            > 0
    );
    assert!(app.minimized.is_none());
    let choose = |app: &mut App, label: &str| {
        let [message] = click_label(app, Size::new(840., 540.), label)
            .try_into()
            .unwrap();
        let _ = app.update(message);
    };
    let _ = app.update(Message::StartupChoice(id, Choice::Stop));
    assert_eq!(app.startup.prompt, Some(Prompt::Slow));
    choose(&mut app, "Остановить…");
    assert_eq!(app.startup.prompt, Some(Prompt::Confirm));
    let _ = app.update(Message::StartupChoice(id - 1, Choice::Stop));
    assert_eq!(app.startup.prompt, Some(Prompt::Confirm));
    choose(&mut app, "Подождать");
    assert!(app.startup.prompt.is_none());
    let _ = app.update(Message::LaunchProgress(id, game::Event::Slow));
    choose(&mut app, "Остановить…");
    let _ = app.update(Message::LaunchProgress(id, game::Event::Ready));
    let _ = app.update(Message::StartupChoice(id, Choice::Stop));
    assert!(app.startup.prompt.is_none());
    assert_eq!(app.job, Some(Job::Game));
    let _ = app.update(Message::Exited(id, Ok(())));
}

#[test]
fn confirmed_stop_keeps_the_launcher_busy_until_observed_exit() {
    use crate::app::launch::{Choice, Prompt};
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample(dir.path());
    let lease = Arc::new(Lease::install(dir.path(), ID).unwrap());
    let _task = app.start(lease, |_| async { Err(Failure::Spawn) });
    let id = app.job_id;
    let _ = app.update(Message::LaunchProgress(id, game::Event::Slow));
    let _ = app.update(Message::StartupChoice(id, Choice::Ask));
    let [message] = click_label(&app, Size::new(840., 540.), "Завершить")
        .try_into()
        .unwrap();
    let _ = app.update(message);
    assert_eq!(app.startup.prompt, Some(Prompt::Stopping));
    assert_eq!(app.update(Message::Play).units(), 0);
    assert_eq!(app.job, Some(Job::Starting));
    let _ = app.update(Message::Exited(id, Err(Failure::Stopped)));
    assert!(app.job.is_none() && app.startup.prompt.is_none() && app.error.is_none());
    assert_eq!(app.notice, Some(Failure::Stopped.to_string()));
}
