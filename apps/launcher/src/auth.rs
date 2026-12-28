//! Public desktop application. Only the refresh token is persisted, via the OS.
use anyhow::{Context, Result, bail, ensure};
use oauth2::{CsrfToken, PkceCodeChallenge};
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt;
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const AUTH: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPES: &str = "XboxLive.signin offline_access";
const MINECRAFT: &str = "https://api.minecraftservices.com";

pub struct Account {
    pub name: String,
    pub uuid: String,
    pub xuid: String,
    pub access: String,
    expires: Instant,
}

impl Account {
    pub fn needs_refresh(&self) -> bool {
        self.expires <= Instant::now() + Duration::from_secs(120)
    }
}
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Account(<redacted>)")
    }
}

#[cfg(windows)]
mod vault {
    use anyhow::{Context, Result};
    use std::{collections::HashMap, sync::Arc};
    fn entry(id: &str) -> Result<keyring_core::Entry> {
        let store: Arc<keyring_core::CredentialStore> = windows_native_keyring_store::Store::new()?;
        Ok(keyring_core::Entry::new_in_store_with_modifiers(
            &store,
            "MineRust.Microsoft",
            id,
            &HashMap::from([("persistence", "local")]),
        )?)
    }
    pub fn save(id: &str, token: &str) -> Result<()> {
        entry(id)?
            .set_secret(token.as_bytes())
            .context("Не удалось сохранить вход в диспетчере учётных данных Windows")
    }
    pub fn read(id: &str) -> Result<Option<String>> {
        match entry(id)?.get_secret() {
            Ok(value) => Ok(Some(
                String::from_utf8(value).context("Повреждённая запись MineRust")?,
            )),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn remove(id: &str) -> Result<()> {
        match entry(id)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(not(windows))]
mod vault {
    use anyhow::{Result, bail};
    pub fn read(_: &str) -> Result<Option<String>> {
        Ok(None)
    }
    pub fn save(_: &str, _: &str) -> Result<()> {
        bail!("Хранение сессии доступно в Windows")
    }
    pub fn remove(_: &str) -> Result<()> {
        Ok(())
    }
}

pub fn logout(id: &str) -> Result<()> {
    if !id.is_empty() {
        vault::remove(id)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct MsToken {
    access_token: String,
    refresh_token: Option<String>,
}

fn parse_reply(target: &str, state: &str) -> Option<Result<String>> {
    if !target.starts_with("/?") {
        return None;
    }
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    let param = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    if param("state").as_deref() != Some(state) {
        return None;
    }
    if param("error").is_some() {
        return Some(Err(anyhow::anyhow!(
            "Пользователь отменил вход или Microsoft отказал в доступе"
        )));
    }
    Some(
        param("code")
            .filter(|s| !s.is_empty())
            .context("Microsoft не вернул код входа"),
    )
}

async fn callback(mut socket: TcpStream, state: &str, port: u16) -> Result<Option<Result<String>>> {
    let mut buffer = vec![0u8; 16 * 1024];
    let mut len = 0;
    while len < buffer.len() {
        let n = socket.read(&mut buffer[len..]).await?;
        if n == 0 {
            return Ok(None);
        }
        len += n;
        if buffer[..len].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let Ok(request) = std::str::from_utf8(&buffer[..len]) else {
        return Ok(None);
    };
    let host = format!("host: localhost:{port}");
    let result = request
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|s| s.split_ascii_whitespace().next())
        .filter(|_| request.lines().any(|h| h.eq_ignore_ascii_case(&host)))
        .and_then(|target| parse_reply(target, state));
    let (status, body) = if result.is_some() {
        ("200 OK", "Вернитесь в MineRust. Эту вкладку можно закрыть.")
    } else {
        ("400 Bad Request", "Запрос не относится к текущему входу.")
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(reply.as_bytes()).await;
    Ok(result)
}

async fn browser_login(http: &Client, id: &str) -> Result<MsToken> {
    ensure!(cfg!(target_os = "windows"), "Вход доступен на Windows");
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect = format!("http://localhost:{port}");
    let (pkce, verifier) = PkceCodeChallenge::new_random_sha256();
    let state = CsrfToken::new_random();
    let mut url = Url::parse(AUTH)?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", id),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        ("response_mode", "query"),
        ("scope", SCOPES),
        ("state", state.secret()),
        ("code_challenge", pkce.as_str()),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ]);
    open::that_detached(url.as_str()).map_err(|_| anyhow::anyhow!("Не удалось открыть браузер"))?;
    let code = timeout(Duration::from_secs(180), async {
        loop {
            let (socket, _) = listener.accept().await?;
            if let Ok(Ok(Some(answer))) = timeout(
                Duration::from_secs(3),
                callback(socket, state.secret(), port),
            )
            .await
            {
                return answer;
            }
        }
    })
    .await
    .context("Время ожидания входа истекло. Попробуйте ещё раз")??;
    drop(listener);
    let response = http
        .post(TOKEN)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", id),
            ("redirect_uri", &redirect),
            ("code_verifier", verifier.secret()),
            ("scope", SCOPES),
        ])
        .send()
        .await?;
    ensure!(
        response.status().is_success(),
        "Microsoft отклонил запрос. Проверьте Client ID и адрес возврата http://localhost"
    );
    response.json().await.context("Неожиданный ответ Microsoft")
}

pub async fn login(http: &Client, id: &str, interactive: bool) -> Result<Option<Account>> {
    ensure!(!id.is_empty(), "Укажите Client ID в настройках");
    let token = if interactive {
        browser_login(http, id).await?
    } else {
        let Some(refresh) = vault::read(id)? else {
            return Ok(None);
        };
        let response = http
            .post(TOKEN)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", id),
                ("scope", SCOPES),
                ("refresh_token", &refresh),
            ])
            .send()
            .await?;
        ensure!(
            response.status().is_success(),
            "Не удалось обновить вход Microsoft. Войдите заново"
        );
        response.json::<MsToken>().await?
    };
    // Preserve a rotated refresh token even if a later service is temporarily down.
    // For a new account only keep a session after the Minecraft profile is confirmed.
    if !interactive && let Some(refresh) = &token.refresh_token {
        vault::save(id, refresh)?;
    }
    let account = minecraft(http, &token.access_token).await?;
    if interactive {
        let refresh = token
            .refresh_token
            .context("Microsoft не предоставил обновляемую сессию")?;
        vault::save(id, &refresh)?;
    }
    Ok(Some(account))
}

async fn service(response: Response, step: &str) -> Result<Value> {
    let status = response.status();
    if step == "Minecraft Services" && status == StatusCode::FORBIDDEN {
        bail!("Minecraft Services отказал в доступе (403). Проверьте разрешение для App ID")
    }
    if step == "Профиль" && status == StatusCode::NOT_FOUND {
        bail!("Создайте игровой профиль Java Edition в своём аккаунте Minecraft")
    }
    ensure!(
        status.is_success(),
        "{step} — ошибка HTTP {}",
        status.as_u16()
    );
    response
        .json()
        .await
        .with_context(|| format!("{step} — ответ не распознан"))
}

fn field<'a>(json: &'a Value, path: &str) -> Result<&'a str> {
    json.pointer(path)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .context("Сервис не вернул обязательные данные входа")
}

fn entitled(json: &Value) -> bool {
    json["items"].as_array().is_some_and(|items| {
        items.iter().any(|i| {
            matches!(
                i["name"].as_str(),
                Some("game_minecraft" | "product_minecraft")
            )
        })
    })
}

async fn minecraft(http: &Client, token: &str) -> Result<Account> {
    let xbox=service(http.post("https://user.auth.xboxlive.com/user/authenticate").json(&json!({
        "Properties":{"AuthMethod":"RPS","SiteName":"user.auth.xboxlive.com","RpsTicket":format!("d={token}")},
        "RelyingParty":"http://auth.xboxlive.com","TokenType":"JWT"
    })).send().await?,"Xbox Live").await?;
    let xsts = service(
        http.post("https://xsts.auth.xboxlive.com/xsts/authorize")
            .json(&json!({
                "Properties":{"SandboxId":"RETAIL","UserTokens":[field(&xbox,"/Token")?]},
                "RelyingParty":"rp://api.minecraftservices.com/","TokenType":"JWT"
            }))
            .send()
            .await?,
        "Xbox XSTS",
    )
    .await?;
    let user = field(&xsts, "/DisplayClaims/xui/0/uhs")?;
    let identity = format!("XBL3.0 x={user};{}", field(&xsts, "/Token")?);
    let session = service(
        http.post(format!("{MINECRAFT}/authentication/login_with_xbox"))
            .json(&json!({"identityToken":identity}))
            .send()
            .await?,
        "Minecraft Services",
    )
    .await?;
    let access = field(&session, "/access_token")?;
    let rights = service(
        http.get(format!("{MINECRAFT}/entitlements/mcstore"))
            .bearer_auth(access)
            .send()
            .await?,
        "Проверка лицензии",
    )
    .await?;
    ensure!(
        entitled(&rights),
        "Для этого аккаунта не подтверждено право на Minecraft Java Edition"
    );
    let profile = service(
        http.get(format!("{MINECRAFT}/minecraft/profile"))
            .bearer_auth(access)
            .send()
            .await?,
        "Профиль",
    )
    .await?;
    let uuid = uuid::Uuid::parse_str(field(&profile, "/id")?)?
        .simple()
        .to_string();
    let xuid = xsts
        .pointer("/DisplayClaims/xui/0/xid")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(Account {
        name: field(&profile, "/name")?.into(),
        uuid,
        xuid: xuid.into(),
        access: access.into(),
        expires: Instant::now()
            + Duration::from_secs(session["expires_in"].as_u64().unwrap_or(3600).min(86400)),
    })
}

#[cfg(test)]
mod tests {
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
}
