use super::*;
use iced_runtime::core::renderer::{Headless, Style};
use std::path::Path;

fn render(app: &App, destination: &Path, name: &str, width: u32, height: u32) {
    let mut renderer = iced::Renderer::new(view::FONT, iced::Pixels(16.));
    let mut ui = UserInterface::build(
        app.view(),
        Size::new(width as f32, height as f32),
        user_interface::Cache::new(),
        &mut renderer,
    );
    let _ = ui.update(
        &[Event::Window(window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))],
        mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut Vec::new(),
    );
    ui.draw(
        &mut renderer,
        &Theme::Dark,
        &Style {
            text_color: view::FG,
        },
        mouse::Cursor::Unavailable,
    );
    let pixels = renderer.screenshot(Size::new(width, height), 1., view::BG);
    image::save_buffer(
        destination.join(format!("{name}.png")),
        &pixels,
        width,
        height,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[tokio::test]
#[ignore = "Renders launcher previews with Mojang version data into target/launcher-preview"]
async fn render_previews() {
    let destination = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/launcher-preview");
    std::fs::create_dir_all(&destination).unwrap();
    // Never use the local profile, saved credentials or application ID in screenshots.
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), download::client().unwrap());
    app.prefs.client_id.clear();
    app.draft = app.prefs.clone();
    let load = app.load();
    render(&app, &destination, "loading", 840, 540);
    run_task(&mut app, load).await;
    let snapshot = |app: &App, name: &str| render(app, &destination, name, 1040, 654);
    app.memory = Memory {
        total: 16 << 30,
        available: 9 << 30,
    };
    snapshot(&app, "home");
    render(&app, &destination, "small", 840, 540);
    {
        let _ = app.job(Job::Login, Task::none());
        app.login.step = auth::Step::Minecraft;
        render(&app, &destination, "sign-in", 840, 540);
        let _ = app.job(Job::Restore, Task::none());
        let error = anyhow::Error::new(auth::Temporary(
            "Нет связи с сервисом «Minecraft Services». Проверьте подключение к интернету".into(),
        ));
        let _ = app.update(Message::SignedIn(app.job_id, Err(error.into())));
        render(&app, &destination, "retry-sign-in", 840, 540);
        app.login = Default::default();
        let _ = app.job(Job::Download(Target::Play), Task::none());
        app.progress = Progress::preview(642_500_000, 1_019_000_000, 2351, 4349, 8_800_000);
        render(&app, &destination, "download", 840, 540);
        app.progress.pause(true);
        app.page = Page::Library;
        render(&app, &destination, "paused", 840, 540);
        app.abort = None;
        app.job = None;
        app.page = Page::Home;
        app.progress = Progress::default();
    }
    {
        use crate::app::updater::State;
        let release = crate::updates::tests::update(&[0; 100]);
        app.updater.state = State::Available(release.clone());
        snapshot(&app, "update");
        render(&app, &destination, "update-small", 840, 540);
        app.updater.state =
            State::Downloading(release.clone(), Progress::preview(63, 100, 0, 1, 7));
        render(&app, &destination, "updating", 840, 540);
        app.updater.state = State::Ready(release);
        render(&app, &destination, "restart", 840, 540);
        app.updater.state = State::Idle;
    }
    let _ = app.update(Message::ToggleVersions);
    let _ = app.update(Message::FilterVersions("1.21".into()));
    snapshot(&app, "versions");
    let _ = app.update(Message::DismissVersions);
    let scan = app.update(Message::Go(Page::Library));
    run_task(&mut app, scan).await;
    let check = app.update(Message::Inspect);
    run_task(&mut app, check).await;
    render(&app, &destination, "checked", 840, 540);
    let _ = app.update(Message::Go(Page::Settings));
    // Keep host JDK paths and Windows account names out of screenshots.
    let selected = app.plan.take();
    let mut example = crate::installations::tests::plan(dir.path(), "1.21.1");
    example.java_source = crate::java::Source::Managed {
        present: false,
        other: vec![],
    };
    app.plan = Some(Arc::new(example));
    app.memory = Memory {
        total: 16 << 30,
        available: 9 << 30,
    };
    snapshot(&app, "settings");
    render(&app, &destination, "settings-small", 840, 540);
    app.draft.auto_memory = false;
    app.draft.memory_gb = 12;
    render(&app, &destination, "manual-memory", 840, 540);
    app.draft = app.prefs.clone();
    app.section = Section::Window;
    render(&app, &destination, "behavior", 840, 540);
    app.section = Section::Java;
    app.runtimes.rows = vec![crate::java::Runtime {
        exe: r"C:\Users\Player\AppData\Roaming\PrismLauncher\java\java-runtime-delta\bin\java.exe"
            .into(),
        version: "21.0.13.1".into(),
        major: 21,
        arch: "x64",
        origin: crate::java::Origin::External,
    }];
    app.runtimes.status = Some("Поиск завершён за 1,26 с".into());
    app.runtimes.full = true;
    snapshot(&app, "java-manager");
    render(&app, &destination, "java-small", 840, 540);
    app.runtimes.show_downloads = true;
    app.runtimes.edit_path = true;
    snapshot(&app, "java-expanded");
    app.runtimes.show_downloads = false;
    app.runtimes.edit_path = false;
    app.select_java(app.runtimes.rows[0].exe.clone()).unwrap();
    snapshot(&app, "java-choice");
    app.draft = app.prefs.clone();
    let example = Arc::get_mut(app.plan.as_mut().unwrap()).unwrap();
    example.java_source = crate::java::Source::System("21.0.13".into());
    example.java = r"C:\Program Files\Java\jdk-21\bin\java.exe".into();
    app.runtimes.rows.insert(
        0,
        crate::java::Runtime {
            exe: example.java.clone(),
            version: "21.0.13".into(),
            major: 21,
            arch: "x64",
            origin: crate::java::Origin::System,
        },
    );
    render(&app, &destination, "java-system", 840, 540);
    app.plan = selected;
    let _ = app.update(Message::Go(Page::Account));
    snapshot(&app, "account");
    let _ = app.update(Message::Go(Page::Registration));
    snapshot(&app, "registration");
    let scan = app.update(Message::Go(Page::Library));
    run_task(&mut app, scan).await;
    snapshot(&app, "library-empty");
    // The following screenshots use temporary file-size fixtures, never a playable installation.
    use crate::installations::tests::fixture;
    fixture(dir.path(), "1.21.1", 26 * 1024 * 1024);
    fixture(dir.path(), "1.20.1", 22 * 1024 * 1024);
    let damaged = fixture(dir.path(), "1.19.4", 21 * 1024 * 1024);
    std::fs::File::options()
        .write(true)
        .open(damaged.join("client.jar"))
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();
    let scan = app.scan_library();
    run_task(&mut app, scan).await;
    // Optionally exercise both skin layers with an explicitly provided test PNG.
    if let Some(path) = std::env::var_os("MINERUST_PREVIEW_SKIN") {
        let mut account = Account::fixture();
        let texture = "preview".to_owned();
        account.skin = Some(texture.clone());
        app.account = Some(Arc::new(account));
        app.avatar = Some(avatar::Head::from_png(texture, &std::fs::read(path).unwrap()).unwrap());
    }
    snapshot(&app, "library-demo");
    render(&app, &destination, "library-small", 840, 540);
    let _ = app.update(Message::ToggleVersions);
    render(&app, &destination, "library-catalog", 840, 540);
    let _ = app.update(Message::DismissVersions);
    let _ = app.update(Message::Library(library::Action::AskRemove(
        "1.21.1".into(),
    )));
    render(&app, &destination, "library-confirm", 840, 540);
    let _ = app.update(Message::Go(Page::Home));
    render(&app, &destination, "home-installed", 840, 540);
    snapshot(&app, "home-profile");
    let _ = app.update(Message::ToggleVersions);
    snapshot(&app, "home-menu");
    render(&app, &destination, "home-menu-small", 840, 540);
    let _ = app.update(Message::DismissVersions);
    app.journal = Journal::default();
    app.journal.enable(dir.path());
    app.journal.prepare("1.21.1", 21, 4);
    app.journal.info("Подготовка к запуску");
    app.journal.success("Java и файлы игры проверены");
    app.journal.info("Запуск процесса игры");
    app.job = Some(Job::Starting);
    let _ = app.update(Message::Spawned(app.job_id));
    let _ = app.update(Message::LaunchProgress(app.job_id, game::Event::Slow));
    render(&app, &destination, "slow-start", 840, 540);
    let _ = app.update(Message::StartupChoice(
        app.job_id,
        crate::app::launch::Choice::Ask,
    ));
    render(&app, &destination, "confirm-stop", 840, 540);
    app.startup = Default::default();
    app.job = Some(Job::Game);
    render(&app, &destination, "running", 840, 540);
    app.recovered_version = Some(app.prefs.version.clone());
    render(&app, &destination, "recovered-game", 840, 540);
    app.recovered_version = None;
    let _ = app.update(Message::Exited(
        app.job_id,
        Err(game::Failure::Exit {
            code: Some(1),
            cause: game::Cause::Memory,
        }),
    ));
    render(&app, &destination, "launch-error", 840, 540);
    let failure = app.error.clone();
    let measure = app.update(Message::ToggleJournal);
    super::launch::drive(&mut app, measure).await;
    assert_eq!(app.error, failure);
    app.usage.as_mut().unwrap().free = Some(128 << 30);
    snapshot(&app, "journal");
    render(&app, &destination, "journal-small", 840, 540);

    let plan = crate::installations::tests::plan(dir.path(), "1.21.1");
    Lease::install(dir.path(), "1.21.1")
        .unwrap()
        .begin(&plan)
        .unwrap();
    let _ = app.update(Message::ToggleJournal);
    let scan = app.update(Message::Go(Page::Library));
    run_task(&mut app, scan).await;
    snapshot(&app, "resume");
    render(&app, &destination, "resume-small", 840, 540);
    let mut offline = App::new(dir.path().into(), download::client().unwrap());
    offline.prefs.client_id.clear();
    let _ = offline.update(Message::Catalog(
        offline.plan_id,
        Err("Каталог Mojang недоступен".into()),
    ));
    let scan = offline.update(Message::Go(Page::Library));
    run_task(&mut offline, scan).await;
    render(&offline, &destination, "offline", 840, 540);
}
