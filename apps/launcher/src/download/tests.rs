use super::manifest::manifest;
use super::*;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::time::{sleep, timeout};

#[test]
fn rejects_path_and_origin_changes() {
    for s in [
        "../bad",
        "/home",
        "C:/root",
        r"..\file",
        "bin/file:ads",
        "con.txt",
        "nul",
        "bin/.../ok",
    ] {
        assert!(relative(s).is_err(), "{s}");
    }
    assert!(relative("lib/security/cacerts").is_ok());
    assert!(trusted("https://piston-meta.mojang.com.invalid/f").is_err());
    assert!(trusted("http://piston-meta.mojang.com/f").is_err());
}

fn sample(root: &Path, name: &str) -> File {
    File {
        source: Source {
            url: format!("https://libraries.minecraft.net/{name}"),
            size: 3,
            sha1: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
        },
        path: root.join(name),
    }
}

#[tokio::test]
async fn read_only_check_counts_corruption_and_reuses_verified_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Мои игры").join("Тест 1.21.1");
    let files = [
        sample(&root, "ok"),
        sample(&root, "broken"),
        sample(&root, "missing"),
    ];
    let progress = Progress::default();
    let initial = inspect(&root, &files, progress.clone()).await.unwrap();
    assert_eq!((initial.bytes, initial.missing), (9, 3));
    assert!(!root.exists());
    fs::create_dir_all(&root).await.unwrap();
    fs::write(&files[0].path, b"abc").await.unwrap();
    fs::write(&files[1].path, b"bad").await.unwrap();
    let queue = scan(&root, &files, &progress).await.unwrap();
    assert_eq!(
        progress.snapshot(),
        Stage::Checking {
            checked: 3,
            total: 3
        }
    );
    assert_eq!(
        (
            queue.estimate.cached,
            queue.estimate.missing,
            queue.estimate.bytes
        ),
        (1, 2, 6)
    );
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"bad");
    assert!(!files[2].path.exists());

    let (url, server) = responses(&[Send("abc"), Send("abc")]).await;
    let http = mock_client();
    transfer(&root, queue, &progress, |src| {
        assert!(matches!(src.path(), "/broken" | "/missing"));
        http.get(&url)
    })
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(progress.snapshot(), Stage::Ready);
    let cached = scan(&root, &files, &progress).await.unwrap();
    assert_eq!(
        (
            cached.estimate.cached,
            cached.estimate.bytes,
            cached.estimate.disk_bytes
        ),
        (3, 0, 0)
    );
    transfer(&root, cached, &progress, |_| panic!("Unexpected download"))
        .await
        .unwrap();
}

#[tokio::test]
async fn checkpoint_precedes_downloads_and_is_skipped_when_all_files_are_valid() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "client.jar")];
    let http = mock_client();
    let progress = Progress::default();
    for managed in [0, 1] {
        let error = install_with_java(
            &http,
            root,
            &files,
            managed,
            progress.clone(),
            async {
                assert_eq!(managed, 0);
                Ok(())
            },
            async { anyhow::bail!("stop before transfer") },
        )
        .await
        .unwrap_err();
        assert_eq!(error.root_cause().to_string(), "stop before transfer");
        assert!(!files[0].path.exists());
    }
    fs::write(&files[0].path, b"abc").await.unwrap();
    install_with_java(
        &http,
        root,
        &files,
        0,
        progress.clone(),
        async { Ok(()) },
        async { panic!("no download should be marked as interrupted") },
    )
    .await
    .unwrap();
    assert_eq!(progress.snapshot(), Stage::Ready);
}

#[tokio::test]
async fn insufficient_disk_space_stops_before_writing_or_connecting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("До установки");
    let files = [sample(&root, "a"), sample(&root, "b")];
    let progress = Progress::default();
    let mut queue = scan(&root, &files, &progress).await.unwrap();
    queue.estimate = estimate(&queue.pending, files.len(), 8191, 4096).unwrap();
    assert_eq!(queue.estimate.bytes, 6);
    assert_eq!(queue.estimate.disk_bytes, 8192);
    assert!(
        estimate(&queue.pending, files.len(), 8192, 4096)
            .unwrap()
            .check_space()
            .is_ok()
    );
    let err = transfer(&root, queue, &progress, |_| {
        panic!("Unexpected network request")
    })
    .await
    .unwrap_err();
    assert!(err.to_string().contains("Недостаточно места"));
    assert!(!root.exists());
}

fn mock_client() -> Client {
    Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap()
}

// The mock advertises three bytes even when we pause or cut the connection early.
#[derive(Clone, Copy)]
enum Reply {
    Send(&'static str),
    Stall(&'static str),
    Raw(Option<&'static str>, &'static str),
}
use Reply::{Raw, Send, Stall};

const TAIL: &str = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 2-2/3\r\nContent-Length: 1\r\nConnection: close\r\n\r\nc";
const FULL: &str = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";

async fn responses(replies: &[Reply]) -> (String, tokio::task::JoinHandle<()>) {
    let replies = replies.to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for reply in &replies {
            let (mut socket, _) = timeout(Duration::from_secs(10), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut headers = Vec::new();
            while !headers.windows(4).any(|s| s == b"\r\n\r\n") {
                assert!(headers.len() < 8192);
                assert!(socket.read_buf(&mut headers).await.unwrap() > 0);
            }
            let body = match reply {
                Raw(expected, raw) => {
                    let headers = std::str::from_utf8(&headers).unwrap().to_ascii_lowercase();
                    let range = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("range: "));
                    assert_eq!(range, *expected);
                    socket.write_all(raw.as_bytes()).await.unwrap();
                    continue;
                }
                Send(body) | Stall(body) => body,
            };
            let response =
                format!("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n{body}");
            socket.write_all(response.as_bytes()).await.unwrap();
            if matches!(reply, Stall(_)) {
                let _ = timeout(Duration::from_secs(6), socket.read_u8()).await;
            }
        }
    });
    (url, server)
}

fn digest(body: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::new();
    for byte in Sha1::digest(body) {
        write!(&mut output, "{byte:02x}").unwrap();
    }
    output
}

#[tokio::test]
async fn manifests_reuse_only_verified_bytes_and_heal_a_corrupt_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let hash = digest(b"123");
    let cache = Some((root, hash.as_str()));
    let path = root.join(format!("cache/manifests/{hash}.json"));
    let http = mock_client();
    let (url, server) = responses(&[Send("123"), Send("123"), Send("456")]).await;
    let request = || http.get(&url);
    assert_eq!(manifest::<u32>(request, cache).await.unwrap(), 123);
    assert_eq!(fs::read(&path).await.unwrap(), b"123");
    // Neither the local filename nor the display-only version list is authoritative.
    let offline = || panic!("Unexpected request for a verified manifest");
    assert_eq!(manifest::<u32>(offline, cache).await.unwrap(), 123);
    assert!(
        json::<u32>(&http, "https://example.invalid/", cache)
            .await
            .is_err()
    );
    assert!(
        manifest::<u32>(offline, Some((root, "../bad")))
            .await
            .is_err()
    );
    fs::write(&path, "321").await.unwrap();
    assert_eq!(manifest::<u32>(request, cache).await.unwrap(), 123);
    assert_eq!(fs::read(&path).await.unwrap(), b"123");
    let changed = digest(b"456");
    assert_eq!(
        manifest::<u32>(request, Some((root, &changed)))
            .await
            .unwrap(),
        456
    );
    server.await.unwrap();
}

#[tokio::test]
async fn asset_index_is_accounted_once_and_written_only_during_install() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut index = sample(root, "cache/assets/indexes/17.json");
    index.source.sha1 = digest(b"123");
    let files = [index];
    let (url, server) = responses(&[Send("123")]).await;
    let hash = &files[0].source.sha1;
    let data: u32 = manifest(|| mock_client().get(&url), Some((root, hash)))
        .await
        .unwrap();
    assert_eq!(data, 123);
    server.await.unwrap();
    let progress = Progress::default();
    let queue = scan(root, &files, &progress).await.unwrap();
    assert_eq!((queue.estimate.bytes, queue.saved), (0, 3));
    assert!(queue.estimate.disk_bytes >= 3);
    assert!(!files[0].path.exists());
    transfer(root, queue, &progress, |_| {
        panic!("Unexpected second index request")
    })
    .await
    .unwrap();
    assert_eq!(fs::read(&files[0].path).await.unwrap(), b"123");
    fs::write(&files[0].path, "bad").await.unwrap();
    fs::write(root.join(format!("cache/manifests/{hash}.json")), "bad")
        .await
        .unwrap();
    let queue = scan(root, &files, &progress).await.unwrap();
    assert_eq!((queue.estimate.bytes, queue.saved), (3, 0));
    let (url, server) = responses(&[Send("123")]).await;
    transfer(root, queue, &progress, |_| mock_client().get(&url))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(&files[0].path).await.unwrap(), b"123");
}

#[tokio::test]
async fn bad_manifest_or_unavailable_cache_cannot_replace_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let http = mock_client();
    let (url, server) = responses(&[Send("bad"), Send("321"), Send("123")]).await;
    let request = || http.get(&url);
    let hash = digest(b"123");
    let bad = digest(b"bad");
    for digest in [&bad, &hash] {
        assert!(
            manifest::<u32>(request, Some((root, digest)))
                .await
                .is_err()
        );
        assert!(!root.join("cache").exists());
    }
    fs::write(root.join("cache"), b"occupied").await.unwrap();
    assert_eq!(
        manifest::<u32>(request, Some((root, &hash))).await.unwrap(),
        123
    );
    assert_eq!(fs::read(root.join("cache")).await.unwrap(), b"occupied");
    server.await.unwrap();
}

#[tokio::test]
async fn manifest_retries_truncation_and_stops_on_bad_integrity_or_invalid_json() {
    let http = mock_client();
    let (url, server) = responses(&[Send("1"), Send("123")]).await;
    let n: u32 = manifest(|| http.get(&url), None).await.unwrap();
    assert_eq!(n, 123);
    server.await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (body, digest, text) in [
        ("bad", None, "прочитать ответ"),
        (
            "123",
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            "контрольная сумма",
        ),
    ] {
        let (url, server) = match body {
            "bad" => responses(&[Send("bad")]).await,
            _ => responses(&[Send("123")]).await,
        };
        let calls = std::cell::Cell::new(0);
        let err = manifest::<u32>(
            || {
                calls.set(calls.get() + 1);
                http.get(&url)
            },
            digest.map(|hash| (dir.path(), hash)),
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert!(err.to_string().contains(text));
        assert_eq!(calls.get(), 1);
    }
}

#[tokio::test]
async fn manifest_retries_are_limited_and_do_not_leak_the_url() {
    let (url, server) = responses(&[Send("1"), Send("2"), Send("3")]).await;
    let http = mock_client();
    let error = manifest::<u32>(|| http.get(format!("{url}/private-marker")), None)
        .await
        .unwrap_err();
    server.await.unwrap();
    let message = format!("{error:#}");
    assert!(message.contains("прервалась"));
    assert!(!message.contains("private-marker") && !message.contains(&url));
}

#[tokio::test]
async fn runtime_must_pass_before_any_game_file_and_progress_is_cumulative() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let files = [sample(root, "runtime"), sample(root, "client")];
    let progress = Progress::default();
    let http = mock_client();
    let mut queue = scan(root, &files, &progress).await.unwrap();
    queue.pending.sort_by_key(|p| std::cmp::Reverse(p.index));
    let (url, server) = responses(&[Send("abc"), Send("abc")]).await;
    transfer_in_order(
        root,
        queue,
        &progress,
        |source| {
            if source.path() == "/client" {
                assert!(matches!(
                    progress.snapshot(),
                    Stage::Downloading {
                        received: 3,
                        bytes: 6,
                        finished: 1,
                        files: 2,
                    }
                ));
            }
            http.get(&url)
        },
        1,
        async {
            assert_eq!(progress.snapshot(), Stage::ValidatingJava);
            assert_eq!(fs::read(&files[0].path).await.unwrap(), b"abc");
            assert!(!files[1].path.exists());
            Ok(())
        },
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(progress.snapshot(), Stage::Ready);
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"abc");

    fs::write(&files[1].path, b"old").await.unwrap();
    let queue = scan(root, &files, &progress).await.unwrap();
    let failure = transfer_in_order(
        root,
        queue,
        &progress,
        |_| panic!("Unexpected GET"),
        1,
        async { bail!("Incompatible Java") },
    )
    .await
    .unwrap_err();
    assert_eq!(failure.to_string(), "Incompatible Java");
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"old");
}

#[tokio::test]
async fn truncated_response_is_retried_without_counting_partial_bytes_twice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "first"), sample(root, "interrupted")];
    fs::write(&files[0].path, b"abc").await.unwrap();
    let progress = Progress::default();
    let queue = scan(root, &files, &progress).await.unwrap();
    let (url, server) = responses(&[Send("ab"), Send("abc")]).await;
    let http = mock_client();
    transfer(root, queue, &progress, |source| {
        assert_eq!(source.path(), "/interrupted");
        assert!(matches!(
            progress.snapshot(),
            Stage::Downloading {
                received: 0,
                bytes: 3,
                ..
            }
        ));
        http.get(&url)
    })
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(progress.snapshot(), Stage::Ready);
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"abc");
    assert!(partial::inventory(root, false).unwrap().is_empty());
}

#[tokio::test]
async fn repeated_disconnects_stop_after_three_attempts_and_leave_the_cache_intact() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "broken")];
    fs::write(&files[0].path, b"old").await.unwrap();
    let progress = Progress::default();
    let queue = scan(root, &files, &progress).await.unwrap();
    let (url, server) = responses(&[Send("a"), Send("ab"), Send("a")]).await;
    let http = mock_client();
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let err = transfer(root, queue, &progress, |_| {
        attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        http.get(&url)
    })
    .await
    .unwrap_err();
    server.await.unwrap();
    assert_eq!(attempts.into_inner(), 3);
    let message = format!("{err:#}");
    assert!(message.contains("Проверьте подключение"));
    assert!(!message.contains(&url));
    assert_eq!(fs::read(&files[0].path).await.unwrap(), b"old");
    assert_eq!(partial::inventory(root, false).unwrap().len(), 1);
}

#[tokio::test]
async fn pause_between_body_chunks_resumes_without_a_second_request() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "client.jar")];
    let progress = Progress::default();
    let queue = scan(root, &files, &progress).await.unwrap();
    let http = mock_client();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (send_tail, proceed) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut headers = Vec::new();
        while !headers.windows(4).any(|s| s == b"\r\n\r\n") {
            assert!(headers.len() < 8192 && socket.read_buf(&mut headers).await.unwrap() > 0);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\na")
            .await
            .unwrap();
        proceed.await.unwrap();
        socket.write_all(b"bc").await.unwrap();
    });
    let mut job = Box::pin(transfer(root, queue, &progress, |_| http.get(&url)));
    tokio::select! {
        result = &mut job => panic!("Unexpected completion before pause: {result:?}"),
        result = timeout(Duration::from_secs(5), async {
            while !progress.transfer().is_some_and(|p|p.received==1) {
                sleep(Duration::from_millis(5)).await;
            }
        }) => result.unwrap(),
    }
    assert!(progress.pause(true));
    send_tail.send(()).unwrap();
    server.await.unwrap();
    assert!(timeout(Duration::from_millis(100), &mut job).await.is_err());
    assert_eq!(progress.transfer().unwrap().received, 1);
    assert!(!files[0].path.exists());
    assert!(progress.pause(false));
    timeout(Duration::from_secs(5), job).await.unwrap().unwrap();
    assert_eq!(progress.snapshot(), Stage::Ready);
    assert_eq!(fs::read(&files[0].path).await.unwrap(), b"abc");
    assert!(partial::inventory(root, false).unwrap().is_empty());
}

#[tokio::test]
async fn cancellation_preserves_the_old_file_and_resumes_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "first"), sample(root, "partial")];
    fs::write(&files[0].path, b"abc").await.unwrap();
    fs::write(&files[1].path, b"bad").await.unwrap();
    let progress = Progress::default();
    let queue = scan(root, &files, &progress).await.unwrap();
    let http = mock_client();
    let (url, server) = responses(&[Stall("ab")]).await;
    {
        let job = transfer(root, queue, &progress, |source| {
            assert_eq!(source.path(), "/partial");
            http.get(&url)
        });
        tokio::select! {
            result = job => panic!("Transfer completed before cancellation: {result:?}"),
            result = timeout(Duration::from_secs(5), async {
                while !matches!(progress.snapshot(), Stage::Downloading { received:2, bytes:3, finished:0, .. }) {
                    sleep(Duration::from_millis(5)).await;
                }
                assert!(progress.pause(true));
            }) => result.unwrap(),
        }
    }
    server.abort();
    assert!(matches!(
        progress.snapshot(),
        Stage::Downloading {
            received: 0,
            finished: 0,
            ..
        }
    ));
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"bad");
    assert_eq!(partial::inventory(root, false).unwrap().len(), 1);
    let progress = Progress::default();
    let next = scan(root, &files, &progress).await.unwrap();
    assert_eq!((next.estimate.missing, next.estimate.bytes), (1, 1));
    let (url, server) = responses(&[Raw(Some("bytes=2-"), TAIL)]).await;
    transfer(root, next, &progress, |source| {
        assert_eq!(source.path(), "/partial");
        http.get(&url)
    })
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(&files[1].path).await.unwrap(), b"abc");
    assert!(partial::inventory(root, false).unwrap().is_empty());
}

#[tokio::test]
async fn complete_part_after_a_crash_is_verified_and_published_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = [sample(root, "client.jar")];
    let client = &files[0].path;
    partial::prepare(root).unwrap();
    let part = root.join("cache/partials").join(partial::name(&files[0]));
    let original = root.join("original");
    fs::write(&original, b"abc").await.unwrap();
    fs::hard_link(&original, &part).await.unwrap();
    fs::write(client, b"bad").await.unwrap();
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", local.local_addr().unwrap());
    let http = mock_client();
    let progress = Progress::default();
    let preview = inspect(root, &files, progress.clone()).await.unwrap();
    assert_eq!((preview.bytes, preview.missing), (0, 1));
    assert!(preview.disk_bytes >= 3 && part.is_file());
    let queue = scan_files(root, &files, &progress, true).await.unwrap();
    assert_eq!(fs::read(client).await.unwrap(), b"bad");
    timeout(
        Duration::from_secs(3),
        transfer(root, queue, &progress, |_| http.get(&url)),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        timeout(Duration::from_millis(30), local.accept())
            .await
            .is_err()
    );
    assert!(!part.exists());
    assert_eq!(fs::read(client).await.unwrap(), b"abc");
    fs::write(client, b"new").await.unwrap();
    assert_eq!(fs::read(original).await.unwrap(), b"abc");

    fs::write(&part, b"bad").await.unwrap();
    assert_eq!(
        inspect(root, &files, progress.clone()).await.unwrap().bytes,
        3
    );
    let (url, server) = responses(&[Raw(None, FULL)]).await;
    let queue = scan_files(root, &files, &progress, true).await.unwrap();
    transfer(root, queue, &progress, |_| http.get(&url))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(client).await.unwrap(), b"abc");
}

#[tokio::test]
async fn graceful_eof_without_a_length_retries_only_the_missing_tail() {
    let dir = tempfile::tempdir().unwrap();
    let files = [sample(dir.path(), "client.jar")];
    let progress = Progress::default();
    let queue = scan(dir.path(), &files, &progress).await.unwrap();
    let (url, server) = responses(&[
        Raw(None, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nab"),
        Raw(Some("bytes=2-"), TAIL),
    ])
    .await;
    let http = mock_client();
    transfer(dir.path(), queue, &progress, |_| http.get(&url))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(&files[0].path).await.unwrap(), b"abc");
}

#[tokio::test]
async fn rejected_ranges_and_damaged_prefixes_fall_back_to_a_full_download() {
    const REFUSED: &str = "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\r\n";
    const WRONG: &str =
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-1/3\r\nContent-Length: 1\r\n\r\nc";
    const RANGE: Option<&str> = Some("bytes=2-");
    for (prefix, replies) in [
        ("ab", &[Raw(RANGE, FULL)][..]),
        ("ab", &[Raw(RANGE, REFUSED), Raw(None, FULL)][..]),
        ("ab", &[Raw(RANGE, WRONG), Raw(None, FULL)][..]),
        ("zz", &[Raw(RANGE, TAIL), Raw(None, FULL)][..]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files = [sample(root, "client.jar")];
        partial::prepare(root).unwrap();
        let path = root.join("cache/partials").join(partial::name(&files[0]));
        fs::write(&path, prefix).await.unwrap();
        let progress = Progress::default();
        let queue = scan(root, &files, &progress).await.unwrap();
        assert_eq!(queue.estimate.bytes, 1);
        let (url, server) = responses(replies).await;
        let http = mock_client();
        transfer(root, queue, &progress, |_| http.get(&url))
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(fs::read(&files[0].path).await.unwrap(), b"abc");
        assert!(!path.exists());
    }
}

#[tokio::test]
async fn inspection_preserves_stale_parts_and_install_only_cleans_managed_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    partial::prepare(root).unwrap();
    let cache = root.join("cache/partials");
    let part = |file| cache.join(partial::name(&sample(root, file)));
    let stale = part("old");
    let empty = part("empty");
    let fresh = part("current");
    let foreign = cache.join("other.part");
    std::fs::write(&fresh, "a").unwrap();
    std::fs::write(&empty, "").unwrap();
    for path in [&stale, &foreign] {
        let file = std::fs::File::create(path).unwrap();
        file.set_len(2).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(8 * 86400))
            .unwrap();
    }
    let files = [sample(root, "current")];
    let progress = Progress::default();
    assert_eq!(
        inspect(root, &files, progress.clone()).await.unwrap().bytes,
        2
    );
    assert!(stale.exists() && empty.exists());
    let queue = scan_files(root, &files, &progress, true).await.unwrap();
    assert_eq!(queue.saved, 1);
    assert!(!stale.exists() && !empty.exists());
    assert!(fresh.exists() && foreign.exists());
}

#[tokio::test]
async fn checksum_failure_does_not_replace_a_file_or_report_completion() {
    let dir = tempfile::tempdir().unwrap();
    let file = sample(dir.path(), "broken");
    fs::write(&file.path, b"old").await.unwrap();
    let root = fs::canonicalize(dir.path()).await.unwrap();
    partial::prepare(&root).unwrap();
    let progress = Progress::default();
    progress.set(Stage::Downloading {
        received: 0,
        bytes: 3,
        finished: 0,
        files: 1,
    });
    let (url, server) = responses(&[Send("bad"), Send("abc")]).await;
    let http = mock_client();
    let err = file
        .fetch(http.get(&url), &root, &progress)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("контрольная сумма"));
    assert_eq!(fs::read(&file.path).await.unwrap(), b"old");
    assert!(matches!(
        progress.snapshot(),
        Stage::Downloading {
            received: 0,
            finished: 0,
            ..
        }
    ));
    file.fetch(http.get(&url), &root, &progress).await.unwrap();
    server.await.unwrap();
    assert!(matches!(
        progress.snapshot(),
        Stage::Downloading {
            received: 3,
            finished: 1,
            ..
        }
    ));
}

#[tokio::test]
async fn preview_rejects_bad_sources_and_escaping_paths_even_on_empty_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("empty");
    let mut file = sample(&root, "local");
    file.source.url = "http://localhost/bad".into();
    assert!(inspect(&root, &[file], Progress::default()).await.is_err());
    let mut file = sample(&root, "local");
    file.path = root.join("..").join("escape");
    assert!(inspect(&root, &[file], Progress::default()).await.is_err());
    assert!(!root.exists());
}
