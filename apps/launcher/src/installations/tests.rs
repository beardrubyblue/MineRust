use super::*;
use crate::download;
use serde_json::json;

pub(crate) fn plan(root: &Path, id: &str) -> Plan {
    let dir = root.join("versions").join(id);
    let source = json!({
        "url":"https://libraries.minecraft.net/test",
        "sha1":"a9993e364706816aba3e25717850c26c9cd0d89d",
        "size":3
    });
    let version = serde_json::from_value(json!({
        "id":id, "mainClass":"test", "arguments":{"game":[],"jvm":[]},
        "javaVersion":{"component":"test","majorVersion":if id.starts_with("1.20") || id.starts_with("1.19") {17} else {21}},
        "libraries":[], "downloads":{"client":source},
        "assetIndex":{"id":"fixture","url":"https://libraries.minecraft.net/test","sha1":"a".repeat(40),"size":3}
    })).unwrap();
    Plan {
        version,
        files: vec![download::File {
            source: serde_json::from_value(source).unwrap(),
            path: dir.join(CLIENT),
        }],
        classpath: vec![],
        game_dir: dir.join("game"),
        assets_dir: root.join("cache/assets"),
        asset_id: "fixture".into(),
        log_argument: None,
        java: root.join("runtime/bin/java.exe"),
        java_source: crate::java::Source::Manual,
        runtime_count: 0,
    }
}

// File lengths only. These fixtures never contain any game data.
pub(crate) fn fixture(root: &Path, id: &str, bytes: u64) -> PathBuf {
    let mut plan = plan(root, id);
    let lease = Lease::install(root, id).unwrap();
    let client = &mut plan.files[0];
    client.source.size = bytes;
    File::create(&client.path).unwrap().set_len(bytes).unwrap();
    lease.complete(&plan).unwrap();
    lease.dir
}

#[test]
fn discovery_stays_inside_minerust_and_preserves_numeric_order() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Мои игры");
    assert!(scan(&root).unwrap().is_empty());
    assert!(!root.exists());
    for path in [
        "versions/1.21.1-forge",
        "versions/1.18",
        "versions/26junk",
        "versions/1.20.1/game/saves",
        "runtime/1.21.3",
        "cache/1.19",
        "versions/1.20.2",
    ] {
        let dir = root.join(path);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(if path.ends_with("1.20.2") {
                "1.20.2.jar"
            } else {
                CLIENT
            }),
            b"other",
        )
        .unwrap();
    }
    let external = temp.path().join("external/versions/1.21.4");
    fs::create_dir_all(&external).unwrap();
    fs::write(external.join(CLIENT), b"other").unwrap();
    fixture(&root, "1.21.2", 3);
    fixture(&root, "1.21.10", 4);
    let entries = scan(&root).unwrap();
    assert_eq!(
        entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["1.21.10", "1.21.2"]
    );
    assert!(entries.iter().all(|e| e.state == State::Installed));
    assert_eq!(entries[0].java(), Some(21));
}

#[test]
fn only_a_successful_install_leaves_a_completion_record() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plan = plan(root, "1.21.1");
    let lease = Lease::install(root, "1.21.1").unwrap();
    assert!(scan(root).unwrap().is_empty());
    assert!(lease.complete(&plan).is_err());
    let path = &plan.files[0].path;
    fs::write(path, b"ab").unwrap();
    assert!(lease.complete(&plan).is_err());
    assert_eq!(scan(root).unwrap()[0].state, State::Unverified);
    fs::write(path, b"abc").unwrap();
    lease.complete(&plan).unwrap();
    assert_eq!(scan(root).unwrap()[0].state, State::Installed);
    fs::write(path, b"ab").unwrap();
    assert_eq!(scan(root).unwrap()[0].state, State::Incomplete);
    fs::remove_file(path).unwrap();
    assert_eq!(scan(root).unwrap()[0].state, State::Incomplete);
    let record = fs::read_to_string(lease.dir.join(RECORD)).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&record).unwrap(),
        json!({"id":"1.21.1","client_bytes":3,"java":21})
    );
}

#[test]
fn interrupted_install_survives_restart_before_and_after_the_client_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "1.21.1";
    let plan = plan(root, id);
    Lease::install(root, id).unwrap().begin(&plan).unwrap();
    let pending = scan(root).unwrap().pop().unwrap();
    assert_eq!(pending.state, State::Interrupted);
    assert_eq!(pending.bytes, 0);
    assert_eq!(pending.java(), Some(21));
    fs::write(&plan.files[0].path, b"abc").unwrap();
    assert!(uninstall(root, &pending).is_err());
    assert_eq!(scan(root).unwrap()[0].state, State::Interrupted);
    Lease::install(root, id).unwrap().complete(&plan).unwrap();
    let ready = scan(root).unwrap().pop().unwrap();
    assert_eq!(ready.state, State::Installed);
    Lease::install(root, id).unwrap().begin(&plan).unwrap();
    assert!(uninstall(root, &ready).is_err());
    let repair = scan(root).unwrap().pop().unwrap();
    assert_eq!(repair.state, State::Interrupted);
    fs::create_dir_all(plan.game_dir.join("saves")).unwrap();
    let world = plan.game_dir.join("saves/world");
    fs::write(&world, b"keep").unwrap();
    uninstall(root, &repair).unwrap();
    assert!(scan(root).unwrap().is_empty());
    assert_eq!(fs::read(world).unwrap(), b"keep");
}

#[test]
fn uninstall_keeps_worlds_screenshots_settings_java_cache_and_other_releases() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let version = fixture(root, "1.21.1", 3);
    let other = fixture(root, "1.20.1", 4);
    let keep = [
        version.join("game/saves/test/level.dat"),
        version.join("game/screenshots/keep.png"),
        version.join("game/options.txt"),
        version.join("notes.txt"),
        root.join("cache/assets/example"),
        root.join("runtime/test/java.exe"),
        root.join("settings.toml"),
    ];
    for path in &keep {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"keep").unwrap();
    }
    assert_eq!(open_folder(root, "1.21.1").unwrap(), version.join("game"));
    let entry = scan(root).unwrap().remove(0);
    uninstall(root, &entry).unwrap();
    assert!(!version.join(CLIENT).exists());
    assert!(!version.join(RECORD).exists());
    assert_eq!(scan(root).unwrap().len(), 1);
    assert_eq!(fs::metadata(other.join(CLIENT)).unwrap().len(), 4);
    for path in keep {
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }
}

#[test]
fn validation_refuses_invalid_paths_in_use_and_changed_client() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for invalid in [
        "",
        "..",
        "1.21/../other",
        "1.21.1-fabric",
        r"..\1.21",
        "1.21:1",
        "+1.21",
        "26.1.",
    ] {
        assert!(Lease::install(root, invalid).is_err());
        assert!(open_folder(root, invalid).is_err());
    }
    let version = fixture(root, "1.21.1", 3);
    let entry = scan(root).unwrap().remove(0);
    let held = Lease::install(root, "1.21.1").unwrap();
    assert!(uninstall(root, &entry).is_err());
    assert!(Lease::install(root, "1.21.1").is_err());
    drop(held);
    fs::write(version.join(CLIENT), b"changed").unwrap();
    assert!(uninstall(root, &entry).is_err());
    assert_eq!(fs::read(version.join(CLIENT)).unwrap(), b"changed");
}

#[cfg(unix)]
#[test]
fn never_follows_a_linked_release_or_client() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(CLIENT), b"keep").unwrap();
    fs::create_dir(root.join("versions")).unwrap();
    symlink(&other, root.join("versions/1.20.1")).unwrap();
    assert!(Lease::install(root, "1.20.1").is_err());
    assert!(open_folder(root, "1.20.1").is_err());
    let version = fixture(root, "1.21.1", 4);
    let entry = scan(root).unwrap().remove(0);
    fs::remove_file(version.join(CLIENT)).unwrap();
    symlink(other.join(CLIENT), version.join(CLIENT)).unwrap();
    assert!(uninstall(root, &entry).is_err());
    assert!(scan(root).unwrap().is_empty());
    assert_eq!(fs::read(other.join(CLIENT)).unwrap(), b"keep");
}
