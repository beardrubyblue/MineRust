use super::*;
#[cfg(windows)]
#[test]
#[ignore = "Uses a disposable Windows Credential Manager test entry"]
fn windows_credential_round_trip() {
    let name = format!(
        "test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    assert!(vault::read(&name).unwrap().is_none());
    vault::save(&name, "test-session").unwrap();
    let loaded = vault::read(&name);
    logout(&name).unwrap();
    assert_eq!(loaded.unwrap().as_deref(), Some("test-session"));
    assert!(vault::read(&name).unwrap().is_none());
}

#[tokio::test]
async fn loopback_returns_no_secrets_to_the_browser() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut browser = TcpStream::connect(addr).await.unwrap();
    let (socket, _) = listener.accept().await.unwrap();
    let req = format!(
        "GET /?code=private-value&state=test HTTP/1.1\r\nHost: localhost:{}\r\n\r\n",
        addr.port()
    );
    browser.write_all(req.as_bytes()).await.unwrap();
    let code = callback(socket, "test", addr.port())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(code, "private-value");
    let mut reply = String::new();
    browser.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"));
    assert!(!reply.contains("private-value"));
}
#[test]
fn only_accepts_the_current_login() {
    assert!(parse_reply("/?state=bad&code=x", "ok").is_none());
    assert!(parse_reply("/favicon.ico", "ok").is_none());
    assert!(
        parse_reply("/?state=ok&error=access_denied", "ok")
            .unwrap()
            .is_err()
    );
    assert_eq!(
        parse_reply("/?code=a%2Bb&state=ok", "ok").unwrap().unwrap(),
        "a+b"
    );
}
#[test]
fn requires_java_ownership() {
    assert!(!entitled(&json!({"items":[{"name":"unrelated"}]})));
    assert!(entitled(&json!({"items":[{"name":"product_minecraft"}]})));
}

#[test]
fn rejects_ambiguous_callbacks_and_hides_provider_details() {
    for query in [
        "state=ok&state=bad&code=x",
        "state=ok&code=x&code=y",
        "state=ok&code=x&error=access_denied",
        "state=ok&code=x#fragment",
    ] {
        assert!(parse_reply(&format!("/?{query}"), "ok").is_none());
    }
    let message = parse_reply(
        "/?state=ok&error=access_denied&error_description=private-value",
        "ok",
    )
    .unwrap()
    .unwrap_err()
    .to_string();
    assert!(message.contains("отменён"));
    assert!(!message.contains("private-value"));
}

#[test]
fn reports_actionable_errors_without_echoing_service_responses() {
    let cases = [
        (
            Step::Microsoft,
            400,
            json!({"error":"invalid_client"}),
            "Client ID",
        ),
        (
            Step::Refresh,
            400,
            json!({"error":"invalid_grant"}),
            "заново",
        ),
        (
            Step::Xsts,
            401,
            json!({"XErr":2148916233_u64}),
            "профиль Xbox",
        ),
        (
            Step::Xsts,
            401,
            json!({"XErr":2148916238_u64}),
            "семейной группы",
        ),
        (Step::Minecraft, 403, json!({}), "App ID"),
        (Step::Profile, 404, json!({}), "игровой профиль"),
        (Step::License, 429, json!({}), "попыток"),
    ];
    for (step, status, mut body, hint) in cases {
        body["error_description"] = json!("private-value");
        let err = step.failure(StatusCode::from_u16(status).unwrap(), &body);
        assert!(err.to_string().contains(hint));
        assert!(!format!("{err:#}").contains("private-value"));
    }
}

// Only loopback addresses and synthetic responses are used in these tests.
type Reply = (&'static str, u16, Value);

async fn mock_server(replies: Vec<Reply>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let worker = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (start, status, body) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            loop {
                assert!(raw.len() < 16384);
                assert_ne!(socket.read_buf(&mut raw).await.unwrap(), 0);
                let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let headers = std::str::from_utf8(&raw[..split]).unwrap().to_lowercase();
                let size = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                if raw.len() >= split + 4 + size {
                    break;
                }
            }
            let request = String::from_utf8(raw).unwrap();
            assert!(request.starts_with(&format!("{start} HTTP/")));
            requests.push(request);
            let body = body.to_string();
            let reply = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        requests
    });
    (url, worker)
}

fn mock_client() -> Client {
    Client::builder().no_proxy().build().unwrap()
}

#[test]
fn only_the_active_official_skin_supplies_a_texture_id() {
    let id = "a".repeat(64);
    let skin = |url: String| {
        json!({"skins":[
            {"state":"INACTIVE","url":format!("https://textures.minecraft.net/texture/{}", "b".repeat(64))},
            {"state":"ACTIVE","url":url}
        ]})
    };
    let url = format!("https://textures.minecraft.net/texture/{id}");
    assert_eq!(active_skin(&skin(url.clone())), Some(id.clone()));
    assert_eq!(
        active_skin(&skin(url.replace("https:", "http:"))),
        Some(id.clone())
    );
    for bad in [
        format!("{url}?query"),
        format!("{url}/.."),
        format!("https://example.org/texture/{id}"),
    ] {
        assert!(active_skin(&skin(bad)).is_none());
    }
    assert!(active_skin(&json!({"skins":[]})).is_none());
    assert!(active_skin(&json!({})).is_none());
}

fn successful_replies() -> Vec<Reply> {
    vec![
        ("POST /xbox", 200, json!({"Token":"xbox-ticket"})),
        (
            "POST /xsts",
            200,
            json!({"Token":"xsts-ticket","DisplayClaims":{"xui":[{"uhs":"hash","xid":"42"}]}}),
        ),
        (
            "POST /authentication/login_with_xbox",
            200,
            json!({"access_token":"mc-ticket","expires_in":3600}),
        ),
        (
            "GET /entitlements/mcstore",
            200,
            json!({"items":[{"name":"game_minecraft"}]}),
        ),
        (
            "GET /minecraft/profile",
            200,
            json!({"id":"00000000000040008000000000000001","name":"Player"}),
        ),
    ]
}

async fn mock_minecraft(http: &Client, url: &str, token: &str) -> Result<Account> {
    let services = Endpoints {
        token: &format!("{url}/token"),
        xbox: &format!("{url}/xbox"),
        xsts: &format!("{url}/xsts"),
        minecraft: url,
    };
    let mut steps = Vec::new();
    let result = minecraft(http, &services, token, |step| steps.push(step)).await;
    let expected = [
        Step::Xbox,
        Step::Xsts,
        Step::Minecraft,
        Step::License,
        Step::Profile,
    ];
    assert!(expected.starts_with(&steps));
    if result.is_ok() {
        assert_eq!(steps, expected)
    }
    result
}

#[tokio::test]
async fn code_exchange_profile_and_refresh_use_separate_credentials() {
    let mut replies = successful_replies();
    let texture = "e".repeat(64);
    replies.last_mut().unwrap().2["skins"] = json!([{
        "state": "ACTIVE",
        "url": format!("https://textures.minecraft.net/texture/{texture}")
    }]);
    replies.insert(
        0,
        (
            "POST /token",
            200,
            json!({"access_token":"ms-ticket","refresh_token":"old-refresh"}),
        ),
    );
    replies.push((
        "POST /token",
        200,
        json!({"access_token":"new-ms","refresh_token":"new-refresh"}),
    ));
    let (url, worker) = mock_server(replies).await;
    let http = mock_client();
    let endpoint = format!("{url}/token");
    let ms = redeem_code(
        &http,
        &endpoint,
        "test-app",
        "test-code",
        "http://localhost:12345",
        "test-verifier",
    )
    .await
    .unwrap();
    let user = mock_minecraft(&http, &url, &ms.access_token).await.unwrap();
    assert_eq!(user.name, "Player");
    assert_eq!(user.skin.as_ref(), Some(&texture));
    assert_eq!(user.xuid, "42");
    assert_eq!(user.access, "mc-ticket");
    assert!(!user.needs_refresh());
    assert_eq!(format!("{user:?}"), "Account(<redacted>)");
    let refresh = refresh_token(
        &http,
        &endpoint,
        "test-app",
        ms.refresh_token.as_deref().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(refresh.refresh_token.as_deref(), Some("new-refresh"));
    let reqs = worker.await.unwrap();
    assert!(reqs[0].contains("code_verifier=test-verifier"));
    assert!(reqs[0].contains("code=test-code"));
    assert!(reqs[0].contains("redirect_uri=http%3A%2F%2Flocalhost%3A12345"));
    assert!(!reqs[0].contains("client_secret"));
    assert!(reqs[1].contains("d=ms-ticket"));
    assert!(reqs[2].contains("xbox-ticket"));
    assert!(reqs[3].contains("XBL3.0 x=hash;xsts-ticket"));
    for request in &reqs[4..6] {
        assert!(request.contains("Bearer mc-ticket"));
    }
    assert!(reqs[..6].iter().all(|r| !r.contains("old-refresh")));
    assert!(reqs[6].contains("refresh_token=old-refresh"));
}

#[tokio::test]
async fn missing_game_access_stops_login_before_returning_an_account() {
    let http = mock_client();
    for (index, status, body, hint) in [
        (2, 403, json!({"error":"private-value"}), "App ID"),
        (3, 200, json!({"items":[]}), "право"),
        (3, 200, json!({}), "список прав"),
        (4, 404, json!({}), "профиль"),
        (4, 200, json!({"id":"private-value"}), "ID профиля"),
    ] {
        let mut replies = successful_replies();
        replies.truncate(index + 1);
        replies[index] = (replies[index].0, status, body);
        let (url, worker) = mock_server(replies).await;
        let err = mock_minecraft(&http, &url, "private-value")
            .await
            .unwrap_err();
        assert!(err.to_string().contains(hint));
        assert!(!format!("{err:#}").contains("private-value"));
        worker.await.unwrap();
    }
}

#[tokio::test]
async fn transient_outage_retries_only_the_failed_stage_once() {
    let http = mock_client();
    let mut replies = successful_replies();
    replies.insert(
        3,
        (
            "GET /entitlements/mcstore",
            503,
            json!({"error":"private-value"}),
        ),
    );
    let (url, worker) = mock_server(replies).await;
    let account = mock_minecraft(&http, &url, "test").await.unwrap();
    assert_eq!(account.name, "Player");
    let requests = worker.await.unwrap();
    assert_eq!(requests.len(), 6);
    assert_eq!(requests[3], requests[4]);

    let (url, worker) = mock_server(vec![("GET /profile", 503, json!({})); 2]).await;
    let error = service(http.get(format!("{url}/profile")), Step::Profile)
        .await
        .unwrap_err();
    assert!(error.is::<Temporary>() && error.to_string().contains("503"));
    assert_eq!(worker.await.unwrap().len(), 2);
}

#[tokio::test]
async fn codes_refresh_tokens_and_denied_requests_are_never_replayed() {
    let http = mock_client();
    for (step, status) in [
        (Step::Microsoft, 503),
        (Step::Refresh, 503),
        (Step::Minecraft, 403),
        (Step::Xsts, 429),
    ] {
        let (url, worker) =
            mock_server(vec![("POST /", status, json!({"error":"private-value"}))]).await;
        let err = service(http.post(url), step).await.unwrap_err();
        assert_eq!(err.is::<Temporary>(), status == 503);
        assert!(!format!("{err:#}").contains("private-value"));
        assert_eq!(worker.await.unwrap().len(), 1);
        if status == 503 {
            assert!(err.to_string().contains("503"));
        }
    }
}

#[tokio::test]
async fn lost_connection_is_reported_without_request_details() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/private-value", listener.local_addr().unwrap());
    let disconnect = tokio::spawn(async move { drop(listener.accept().await.unwrap()) });
    let err = service(mock_client().post(url), Step::Microsoft)
        .await
        .unwrap_err();
    disconnect.await.unwrap();
    assert!(err.to_string().contains("Нет связи"));
    assert!(!format!("{err:#}").contains("private-value"));
}
