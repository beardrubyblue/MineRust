use super::*;
use crate::installations::tests::plan;
use std::fs;

fn new_app(root: &std::path::Path) -> App {
    App::new(root.to_owned(), download::client().unwrap())
}

#[test]
fn offline_picker_cannot_install_and_reconnect_uses_the_users_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = new_app(root);
    let load = app.load();
    let _ = app.update(Message::Catalog(app.plan_id, Ok(example_releases())));
    drop(load);
    let raw = fs::read_to_string(root.join("cache/releases.json")).unwrap();
    assert!(!raw.contains("https") && !raw.contains("sha1"));
    let mut offline = new_app(root);
    let _ = offline.load();
    let _ = offline.update(Message::Catalog(offline.plan_id, Err("Нет сети".into())));
    assert!(offline.catalog_warning.as_deref().unwrap().contains("кэша"));
    let version = offline
        .releases
        .iter()
        .find(|r| r.id == "1.20.1")
        .unwrap()
        .clone();
    assert!(!version.supported());
    let _ = offline.update(Message::Select(version));
    assert_eq!(Settings::load(root).unwrap().version, "1.20.1");
    assert!(offline.plan.is_none());
    assert_eq!(offline.update(Message::Play).units(), 0);
    assert_eq!(offline.update(Message::InstallVersion).units(), 0);
    assert!(!root.join("versions").exists());
    let [retry] = click_label(&offline, Size::new(840., 540.), "Повторить")
        .try_into()
        .unwrap();
    let _ = offline.update(retry);
    assert!(offline.loading);
    let _ = offline.update(Message::Catalog(offline.plan_id, Ok(example_releases())));
    let _ = offline.update(Message::Prepared(
        offline.plan_id,
        Ok(Arc::new(plan(root, "1.20.1"))),
    ));
    assert!(offline.catalog_warning.is_none());
    assert!(offline.selected().unwrap().supported());
    assert_eq!(offline.plan.unwrap().version.id, "1.20.1");
}

#[test]
fn unchanged_display_rows_skip_the_write_but_refresh_live_sources() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    catalog::remember(root, &example_releases()).unwrap();
    let file = root.join("cache/releases.json");
    let raw = fs::read_to_string(&file).unwrap() + "\n";
    fs::write(&file, &raw).unwrap();
    let mut app = new_app(root);
    assert!(!app.selected().unwrap().supported());
    let _ = app.update(Message::Catalog(app.plan_id, Ok(example_releases())));
    assert!(app.selected().unwrap().supported());
    assert_eq!(fs::read_to_string(&file).unwrap(), raw);
    let mut changed = example_releases();
    changed.pop();
    let _ = app.update(Message::Catalog(app.plan_id, Ok(changed)));
    assert_eq!(catalog::saved_releases(root).unwrap().len(), 3);
}

#[tokio::test]
async fn superseded_and_closed_plan_requests_are_cancelled_before_polling() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(dir.path());
    let obsolete = app.plan_task(|_| {
        Task::perform(
            async { panic!("Obsolete request should never run") },
            |()| Message::Reload,
        )
    });
    let closing = app.load();
    let _ = app.update(Message::CloseRequested(window::Id::unique()));
    for cancelled in [obsolete, closing] {
        assert!(task::into_stream(cancelled).unwrap().next().await.is_none());
    }
}

#[test]
fn stale_catalog_or_failed_refresh_never_overwrites_a_new_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = new_app(root);
    app.releases = example_releases();
    let active = Arc::new(plan(root, "1.21.1"));
    app.plan = Some(active.clone());
    let _ = app.load();
    let stale = app.plan_id;
    let _ = app.load();
    let _ = app.update(Message::Catalog(stale, Ok(vec![])));
    assert!(app.loading);
    let _ = app.update(Message::Catalog(app.plan_id, Err("Нет сети".into())));
    assert!(Arc::ptr_eq(app.plan.as_ref().unwrap(), &active));
    assert_eq!(app.releases, example_releases());
    let _ = app.load();
    let _ = app.update(Message::Catalog(app.plan_id, Ok(example_releases())));
    let _ = app.update(Message::Prepared(app.plan_id, Err("Обрыв".into())));
    assert!(Arc::ptr_eq(app.plan.as_ref().unwrap(), &active));
    let _ = app.load();
    let old = app.plan_id;
    let _ = app.update(Message::Select(app.releases[3].clone()));
    let _ = app.update(Message::Catalog(old, Err("Устарело".into())));
    let _ = app.update(Message::Prepared(app.plan_id, Err("Нет сети".into())));
    assert_eq!(app.prefs.version, "1.20.1");
    assert!(app.plan.is_none());
    assert!(app.fallback.is_none());
}

#[test]
fn cached_listing_is_untrusted_and_a_changed_manifest_drops_the_old_plan() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    fs::create_dir(&cache).unwrap();
    let saved = cache.join("releases.json");
    fs::write(
        &saved,
        r#"[["../x","2024-01-01T00:00:00Z"],["1.21.1","bad"]]"#,
    )
    .unwrap();
    assert!(new_app(root.path()).releases.is_empty());
    fs::write(&saved, b"broken").unwrap();
    let mut app = new_app(root.path());
    assert!(app.releases.is_empty());
    app.releases = example_releases();
    app.plan = Some(Arc::new(plan(root.path(), "1.21.1")));
    let _ = app.load();
    let mut releases = example_releases();
    releases.retain(|r| r.id != "1.21.1");
    let _ = app.update(Message::Catalog(app.plan_id, Ok(releases)));
    let _ = app.update(Message::Prepared(app.plan_id, Err("Нет сети".into())));
    assert!(app.plan.is_none() && app.fallback.is_none());
}

#[test]
fn recovery_does_not_replace_the_damaged_file_until_user_saves() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join("settings.toml");
    fs::write(&path, "broken = [").unwrap();
    let mut app = new_app(root);
    app.releases = example_releases();
    assert!(app.settings_warning.is_some());
    let _ = app.update(Message::Select(app.releases[3].clone()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken = [");
    let _ = app.update(Message::Go(Page::Settings));
    let _ = app.update(Message::Memory(5));
    let _ = app.update(Message::Save(false));
    assert!(app.settings_warning.is_none());
    let saved = Settings::load(root).unwrap();
    assert_eq!(saved.version, "1.20.1");
    assert_eq!(saved.memory_gb, 5);
}
