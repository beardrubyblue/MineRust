use super::*;
use serde_json::{Value, json};
use std::fs;

pub(crate) fn update(bytes: &[u8]) -> Update {
    Update {
        version: Version::new(0, 1, 1),
        size: bytes.len() as u64,
        id: 12,
        sha256: Sha256::digest(bytes).into(),
    }
}

fn release() -> Value {
    json!({
        "tag_name":"v0.1.1","draft":false,"prerelease":false,
        "assets":[{"id":12,"name":ASSET,"digest":format!("sha256:{:x}",Sha256::digest(b"abc")),
            "size":3,"state":"uploaded","browser_download_url":"https://untrusted.invalid/wrong"}]
    })
}

#[test]
fn only_a_newer_stable_tag_with_one_complete_x64_asset_can_be_installed() {
    let choose = |value: &Value| select(value.to_string().as_bytes(), &Version::new(0, 1, 0));
    let mut entry = release();
    assert_eq!(choose(&entry).unwrap().unwrap().id, 12);
    for (tag, newer) in [("v0.1.0", false), ("v0.0.99", false), ("v0.10.0", true)] {
        entry["tag_name"] = json!(tag);
        assert_eq!(choose(&entry).unwrap().is_some(), newer);
    }
    for (path, value) in [
        ("/draft", json!(true)),
        ("/prerelease", json!(true)),
        ("/tag_name", json!("v0.2.0-beta.1")),
        ("/tag_name", json!("v0.2.0+build")),
        ("/tag_name", json!("../0.2.0")),
        ("/assets/0/state", json!("open")),
        ("/assets/0/id", json!(0)),
        ("/assets/0/name", json!("MineRust.zip")),
        ("/assets/0/size", json!(MAX_SIZE + 1)),
        ("/assets/0/size", json!(0)),
        ("/assets/0/digest", Value::Null),
        ("/assets/0/digest", json!("sha256:abc")),
        (
            "/assets/0/digest",
            json!(format!("sha256:{}", "g".repeat(64))),
        ),
    ] {
        let mut bad = release();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(choose(&bad).is_err(), "{path}");
    }
    let mut duplicate = release();
    let assets = duplicate["assets"].as_array_mut().unwrap();
    assets.push(assets[0].clone());
    assert!(choose(&duplicate).is_err());
}

#[test]
fn only_the_github_release_storage_redirect_is_allowed() {
    for url in [
        "http://release-assets.githubusercontent.com/file",
        "https://release-assets.githubusercontent.com.invalid/f",
        "https://objects.githubusercontent.com@untrusted.invalid/f",
        "https://user@objects.githubusercontent.com/f",
        "https://release-assets.githubusercontent.com:8443/f",
        "file:///test",
        "/relative",
    ] {
        assert!(redirect(url).is_err(), "{url}");
    }
    assert!(redirect("https://release-assets.githubusercontent.com/path?token=sample").is_ok());
}

// Keep the production HTTPS policy intact and inject only the HTTP response.
async fn reply(status: &str, body: &[u8]) -> Response {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let data = body.to_vec();
    tokio::spawn(async move {
        let (mut client, _) = socket.accept().await.unwrap();
        let mut buffer = Vec::new();
        while !buffer.windows(4).any(|s| s == b"\r\n\r\n") {
            assert!(client.read_buf(&mut buffer).await.unwrap() > 0);
        }
        client.write_all(head.as_bytes()).await.unwrap();
        let _ = client.write_all(&data).await;
    });
    Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap()
        .get(url)
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn detects_no_releases_and_recovers_verified_download_after_restart() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("MineRust проверка");
    let current = Version::new(0, 1, 0);
    let raw = serde_json::to_vec(&release()).unwrap();
    let inspect = || async {
        check_response(reply("200 OK", &raw).await, root.clone(), &current)
            .await
            .unwrap()
    };
    assert!(matches!(
        check_response(reply("404 Not Found", b"").await, root.clone(), &current)
            .await
            .unwrap(),
        Check::NoRelease
    ));
    assert!(
        check_response(reply("403 Forbidden", b"").await, root.clone(), &current)
            .await
            .is_err()
    );
    let Check::Available(update) = inspect().await else {
        panic!("expected a new build")
    };
    assert!(!root.exists());
    let progress = Progress::single_file(3);
    assert!(progress.pause(true));
    let mut staging_task = Box::pin(update.stage(reply("200 OK", b"abc").await, &root, &progress));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), &mut staging_task)
            .await
            .is_err()
    );
    assert_eq!(progress.transfer().unwrap().received, 0);
    assert!(!staging(&root, false).unwrap().exists());
    assert!(progress.pause(false));
    staging_task.await.unwrap();
    assert_eq!(progress.transfer().unwrap().received, 3);
    assert!(matches!(inspect().await, Check::Ready(_)));
    let path = staging(&root, false).unwrap();
    for body in [&b"bad"[..], b"ab", b"abcd"] {
        let progress = Progress::single_file(3);
        assert!(
            update
                .stage(reply("200 OK", body).await, &root, &progress)
                .await
                .is_err()
        );
        assert_eq!(progress.transfer().unwrap().received, 0);
        assert_eq!(fs::read(&path).unwrap(), b"abc");
    }
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    fs::write(&path, b"bad").unwrap();
    assert!(matches!(inspect().await, Check::Available(_)));
}

#[test]
fn swap_rechecks_staging_rolls_back_spawn_failure_and_refuses_a_stale_window() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("MineRust проверка");
    let path = temp.path().join("my launcher.exe");
    fs::write(&path, b"old version").unwrap();
    let launcher = Launcher::at(path.clone()).unwrap();
    let update = update(b"abc");
    let stage = staging(&root, true).unwrap();
    fs::write(&stage, b"bad").unwrap();
    assert!(
        launcher
            .replace(&stage, &update, |_, _| panic!("bad digest"), |_| panic!())
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"old version");
    fs::write(&stage, b"abc").unwrap();
    assert!(
        launcher
            .replace(
                &stage,
                &update,
                |_, _| anyhow::bail!("probe failed"),
                |_| panic!()
            )
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"old version");
    let validate = |exe: &Path, version: &Version| {
        assert_eq!(fs::read(exe)?, b"abc");
        assert_eq!(*version, update.version);
        Ok(())
    };
    assert!(
        launcher
            .replace(&stage, &update, validate, |p| {
                assert_eq!(fs::read(p)?, b"abc");
                anyhow::bail!("spawn failed")
            })
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"old version");
    launcher
        .replace(&stage, &update, validate, |_| Ok(()))
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abc");
    assert_eq!(
        fs::read(temp.path().join(".minerust-rollback/my launcher.exe")).unwrap(),
        b"old version"
    );
    assert!(
        launcher
            .replace(&stage, &update, |_, _| panic!(), |_| panic!())
            .is_err()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "Run after packaging/windows/build.ps1 on Windows"]
fn replace_running_windows_image() -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    // Keep an isolated copy of the test process mapped until the parent
    // finishes replacing it. This child never touches the real launcher.
    if std::env::var_os("MINERUST_HOLD_TEST_COPY").is_some() {
        io::copy(&mut io::stdin(), &mut io::sink())?;
        return Ok(());
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Данные игрока");
    let target = temp.path().join("MineRust проверка.exe");
    fs::copy(std::env::current_exe()?, &target)?;
    let launcher = Launcher::at(target.clone())?;
    let exe = std::env::var_os("MINERUST_TEST_INSTALLER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/installer/MineRust-windows-x86_64.exe")
        });
    let bytes = fs::read(&exe)?;
    let mut release = update(&bytes);
    release.version = Version::parse(CURRENT)?;
    let stage = staging(&root, true)?;
    fs::write(&stage, b"truncated")?;
    assert!(install::unpack(&root, &release).is_err());
    fs::write(&stage, bytes)?;
    // The v0.1.0 launcher probes the setup executable directly.
    install::probe(&exe, &release.version)?;
    assert!(install::probe(&exe, &Version::new(0, 0, 0)).is_err());
    let wrong_version = Update {
        version: Version::new(0, 0, 0),
        ..release.clone()
    };
    assert!(install::unpack(&root, &wrong_version).is_err());
    assert_eq!(fs::read_dir(stage.parent().unwrap())?.count(), 1);
    let (extracted, release) = install::unpack(&root, &release)?;
    let source = extracted.path().join("MineRust.exe");
    let expected = std::env::var_os("MINERUST_TEST_BUILD")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/release/minerust-launcher.exe")
        });
    assert_eq!(Sha256::digest(fs::read(expected)?)[..], release.sha256);
    let mut running = Command::new(&target)
        .args([
            "--ignored",
            "--exact",
            "updates::tests::replace_running_windows_image",
        ])
        .creation_flags(0x0800_0000)
        .env("MINERUST_HOLD_TEST_COPY", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    // Exercise the real packaged binary in check-only mode at both paths.
    let result = launcher.replace(
        &source,
        &release,
        |candidate, version| {
            assert!(install::probe(candidate, &Version::new(0, 0, 0)).is_err());
            install::probe(candidate, version)
        },
        |new| install::probe(new, &release.version),
    );
    assert!(running.try_wait()?.is_none());
    drop(running.stdin.take());
    assert!(running.wait()?.success());
    result?;
    release.verify(&target)?;
    assert!(
        temp.path()
            .join(".minerust-rollback/MineRust проверка.exe")
            .is_file()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "Queries public release metadata for MineRust on GitHub"]
async fn live_release_check_only_reads_public_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let result = check(temp.path().to_owned()).await.unwrap();
    assert!(!matches!(result, Check::Ready(_)));
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
}
