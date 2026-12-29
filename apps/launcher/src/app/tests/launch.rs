use super::*;
use crate::installations::{self, tests::plan as sample_plan};
use game::Failure;

const ID: &str = "1.21.1";

fn sample(root: &std::path::Path) -> App {
    let mut app = App::new(root.into(), download::client().unwrap());
    app.loading = false;
    app.account = Some(Arc::new(Account::fixture()));
    app.plan = Some(Arc::new(sample_plan(root, ID)));
    app.journal.enable(root);
    app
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
    let [msg] = click_label(&app, size, "Повторить поиск")
        .try_into()
        .unwrap();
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
        Err("Ошибка обновления".into()),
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
    let _ = app.update(Message::SignedIn(app.job_id, Err("HTTP 403".into())));
    assert!(app.error.as_deref().unwrap().contains("шаг 4 из 6"));
    assert!(app.journal.report().contains("Minecraft Services"));
    assert!(!app.journal.report().contains("test-access-marker"));
    assert!(matches!(
        click_label(&app, Size::new(840., 540.), "Войти заново").as_slice(),
        [Message::Login]
    ));
    assert!(app.account.is_none());
}

async fn drive(app: &mut App, job: Task<Message>) {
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
        [Message::Go(Page::Settings)]
    ));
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
    let job = app.start(lease, async { Err(Failure::Spawn) });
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
    let job = app.start(lease, async {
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
    assert_eq!(app.job, Some(Job::Game));
    assert!(installations::uninstall(temp.path(), &entry).is_err());
    assert_eq!(app.update(Message::Play).units(), 0);
    assert_eq!(app.update(Message::InstallVersion).units(), 0);
    let _ = app.update(Message::Cancel);
    assert_eq!(app.job, Some(Job::Game));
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
    let plan = catalog::prepare_with_java(&http, root.path(), release, "", false)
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
    let again = catalog::prepare_with_java(&http, root.path(), release, "", false)
        .await
        .unwrap();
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
        click_label(&app, Size::new(840., 540.), "Проверить файлы").as_slice(),
        [Message::Inspect]
    ));
    assert!(!report.contains("test-access-marker") && !report.contains("MissingTestClass"));
    assert!(!report.contains(&*root.path().to_string_lossy()));
    assert!(Lease::install(root.path(), ID).is_ok());
}
