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
    run_task(&mut app, load).await;
    let snapshot = |app: &App, name: &str| render(app, &destination, name, 1040, 654);
    snapshot(&app, "home");
    render(&app, &destination, "small", 840, 540);
    let _ = app.update(Message::ToggleVersions);
    let _ = app.update(Message::FilterVersions("1.21".into()));
    snapshot(&app, "versions");
    let _ = app.update(Message::DismissVersions);
    let check = app.update(Message::Inspect);
    run_task(&mut app, check).await;
    render(&app, &destination, "checked", 840, 540);
    let _ = app.update(Message::Go(Page::Settings));
    snapshot(&app, "settings");
    render(&app, &destination, "settings-small", 840, 540);
    let _ = app.update(Message::Go(Page::Account));
    snapshot(&app, "account");
    let _ = app.update(Message::Go(Page::Registration));
    snapshot(&app, "registration");
}
