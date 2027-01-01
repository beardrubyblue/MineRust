//! Public desktop application. Only the refresh token is persisted, via the OS.
use anyhow::{Context, Result, ensure};
use oauth2::{CsrfToken, PkceCodeChallenge};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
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
const SCOPES: &str = "XboxLive.signin offline_access";

struct Endpoints<'a> {
    token: &'a str,
    xbox: &'a str,
    xsts: &'a str,
    minecraft: &'a str,
}

const SERVICES: Endpoints<'static> = Endpoints {
    token: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
    xbox: "https://user.auth.xboxlive.com/user/authenticate",
    xsts: "https://xsts.auth.xboxlive.com/xsts/authorize",
    minecraft: "https://api.minecraftservices.com",
};

pub struct Account {
    pub name: String,
    pub uuid: String,
    pub skin: Option<String>,
    pub xuid: String,
    pub access: String,
    expires: Instant,
}

impl Account {
    #[cfg(test)]
    pub(crate) fn expiring_fixture() -> Self {
        Self {
            expires: Instant::now() + Duration::from_secs(30),
            ..Self::fixture()
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            name: "test-player".into(),
            uuid: "test-account-uuid".into(),
            skin: None,
            xuid: "test-account-xuid".into(),
            access: "test-access-marker".into(),
            expires: Instant::now() + Duration::from_secs(3600),
        }
    }

    pub fn needs_refresh(&self) -> bool {
        self.expires <= Instant::now() + Duration::from_secs(120)
    }
}
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Account(<redacted>)")
    }
}

// Keep only the public texture ID. A missing skin must never prevent sign-in.
fn active_skin(profile: &Value) -> Option<String> {
    let active = profile["skins"]
        .as_array()?
        .iter()
        .find(|s| s["state"] == "ACTIVE")?;
    let url = active["url"].as_str()?;
    let id = url
        .strip_prefix("https://textures.minecraft.net/texture/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/texture/"))?;
    ((40..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| id.to_owned())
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

// Never surface an upstream error description, URL, request body or token in the UI.
fn microsoft_error(error: &str, refresh: bool) -> &'static str {
    match error {
        "access_denied" => "Вход отменён или разрешение на вход не предоставлено",
        "unauthorized_client" | "invalid_client" => {
            "Microsoft не принял приложение. Проверьте Client ID и поддержку личных аккаунтов"
        }
        "invalid_scope" => "Microsoft не принял разрешения приложения для Xbox Live",
        "temporarily_unavailable" | "server_error" => {
            "Сервис Microsoft временно недоступен. Повторите вход позже"
        }
        "invalid_grant" if !refresh => "Код входа недействителен или устарел. Начните вход заново",
        _ if refresh => "Не удалось обновить вход Microsoft. Войдите заново",
        _ => "Microsoft отклонил запрос. Проверьте Client ID и адрес возврата http://localhost",
    }
}

fn parse_reply(target: &str, state: &str) -> Option<Result<String>> {
    if !target.starts_with("/?") || target.contains('#') {
        return None;
    }
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    let (mut received, mut code, mut error) = (None, None, None);
    for (key, value) in url.query_pairs() {
        let param = match key.as_ref() {
            "state" => &mut received,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if param.replace(value).is_some() {
            return None;
        }
    }
    if received.as_deref() != Some(state) || (code.is_some() && error.is_some()) {
        return None;
    }
    if let Some(error) = error {
        return Some(Err(anyhow::anyhow!(microsoft_error(&error, false))));
    }
    Some(
        code.filter(|s| !s.is_empty())
            .map(|s| s.into_owned())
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
    let Some(end) = buffer[..len].windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(None);
    };
    let Ok(request) = std::str::from_utf8(&buffer[..end]) else {
        return Ok(None);
    };
    let host = format!("host: localhost:{port}");
    let result = request
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|s| s.split_ascii_whitespace().next())
        .filter(|_| {
            let mut hosts = request.lines().filter(|h| {
                h.split_once(':')
                    .is_some_and(|(k, _)| k.eq_ignore_ascii_case("host"))
            });
            hosts.next().is_some_and(|h| h.eq_ignore_ascii_case(&host)) && hosts.next().is_none()
        })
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

async fn browser_login(http: &Client, id: &str, step: &mut impl FnMut(Step)) -> Result<MsToken> {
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
    step(Step::Microsoft);
    redeem_code(
        http,
        SERVICES.token,
        id,
        &code,
        &redirect,
        verifier.secret(),
    )
    .await
}

async fn redeem_code(
    http: &Client,
    url: &str,
    id: &str,
    code: &str,
    redirect: &str,
    verifier: &str,
) -> Result<MsToken> {
    let request = http.post(url).form(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", id),
        ("redirect_uri", redirect),
        ("code_verifier", verifier),
        ("scope", SCOPES),
    ]);
    exchange(request, Step::Microsoft).await
}

async fn exchange(request: RequestBuilder, step: Step) -> Result<MsToken> {
    let reply = service(request, step).await?;
    let token: MsToken = serde_json::from_value(reply)
        .map_err(|_| anyhow::anyhow!("Неожиданный ответ Microsoft"))?;
    ensure!(
        !token.access_token.is_empty(),
        "Microsoft не вернул токен входа"
    );
    ensure!(
        token.refresh_token.as_deref() != Some(""),
        "Microsoft вернул пустой токен обновления"
    );
    Ok(token)
}

async fn refresh_token(http: &Client, url: &str, id: &str, refresh: &str) -> Result<MsToken> {
    let request = http.post(url).form(&[
        ("grant_type", "refresh_token"),
        ("client_id", id),
        ("scope", SCOPES),
        ("refresh_token", refresh),
    ]);
    exchange(request, Step::Refresh).await
}

pub async fn login(
    http: &Client,
    id: &str,
    interactive: bool,
    mut step: impl FnMut(Step),
) -> Result<Option<Account>> {
    ensure!(
        !id.is_empty(),
        "Вход в этой сборке MineRust пока не настроен"
    );
    let token = if interactive {
        browser_login(http, id, &mut step).await?
    } else {
        let Some(refresh) = vault::read(id)? else {
            return Ok(None);
        };
        refresh_token(http, SERVICES.token, id, &refresh).await?
    };
    // Preserve a rotated refresh token even if a later service is temporarily down.
    // For a new account only keep a session after the Minecraft profile is confirmed.
    if !interactive && let Some(refresh) = &token.refresh_token {
        vault::save(id, refresh)?;
    }
    let account = minecraft(http, &SERVICES, &token.access_token, step).await?;
    if interactive {
        let refresh = token
            .refresh_token
            .context("Microsoft не предоставил обновляемую сессию")?;
        vault::save(id, &refresh)?;
    }
    Ok(Some(account))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Browser,
    Microsoft,
    Refresh,
    Xbox,
    Xsts,
    Minecraft,
    License,
    Profile,
}

impl Step {
    pub fn status(self) -> (u8, &'static str) {
        match self {
            Self::Browser => (1, "Завершите вход в браузере Microsoft"),
            Self::Microsoft => (1, "Подтверждаем вход Microsoft"),
            Self::Refresh => (1, "Обновляем сессию Microsoft"),
            Self::Xbox => (2, "Подключаемся к Xbox Live"),
            Self::Xsts => (3, "Получаем разрешение Xbox XSTS"),
            Self::Minecraft => (4, "Подключаемся к Minecraft Services"),
            Self::License => (5, "Проверяем право на Java Edition"),
            Self::Profile => (6, "Загружаем профиль Minecraft"),
        }
    }

    pub fn failure_notice(self) -> &'static str {
        match self {
            Self::Browser | Self::Microsoft => "Не удалось завершить вход Microsoft",
            Self::Refresh => "Не удалось обновить сессию Microsoft",
            Self::Xbox => "Не удалось подключиться к Xbox Live",
            Self::Xsts => "Не удалось получить разрешение Xbox XSTS",
            Self::Minecraft => "Не удалось войти в Minecraft Services",
            Self::License => "Право на Java Edition не подтверждено",
            Self::Profile => "Не удалось получить профиль Minecraft",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Browser | Self::Microsoft | Self::Refresh => "Microsoft",
            Self::Xbox => "Xbox Live",
            Self::Xsts => "Xbox XSTS",
            Self::Minecraft => "Minecraft Services",
            Self::License => "Проверка лицензии",
            Self::Profile => "Профиль",
        }
    }

    fn failure(self, status: StatusCode, body: &Value) -> anyhow::Error {
        let message = match (self, status) {
            (_, StatusCode::TOO_MANY_REQUESTS) => "Слишком много попыток входа. Повторите позже",
            (_, status) if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT => {
                return Temporary(format!(
                    "{} временно недоступен (HTTP {})",
                    self.label(),
                    status.as_u16()
                ))
                .into();
            }
            (Self::Microsoft | Self::Refresh, _) => microsoft_error(
                body["error"].as_str().unwrap_or_default(),
                matches!(self, Self::Refresh),
            ),
            (Self::Xsts, StatusCode::UNAUTHORIZED) => match body["XErr"].as_u64() {
                Some(2148916233) => "Проверьте, создан ли профиль Xbox для выбранного аккаунта",
                Some(2148916238) => {
                    "Попросите организатора семейной группы Microsoft проверить доступ к Xbox"
                }
                _ => "Xbox XSTS отклонил вход. Проверьте профиль Xbox и настройки аккаунта",
            },
            (Self::Minecraft, StatusCode::FORBIDDEN) => {
                "Minecraft Services отказал в доступе (403). Проверьте доступ приложения по App ID. Статус заявки Mojang в этом ответе не указан."
            }
            (Self::Profile, StatusCode::NOT_FOUND) => {
                "Создайте игровой профиль Java Edition в своём аккаунте Minecraft"
            }
            _ => return anyhow::anyhow!("{} — ошибка HTTP {}", self.label(), status.as_u16()),
        };
        anyhow::anyhow!(message)
    }
}

// Classify a failure before dropping transport details. The UI can offer
// session recovery without matching a translated message or holding tokens.
#[derive(Debug)]
pub(crate) struct Temporary(pub String);

impl fmt::Display for Temporary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Temporary {}

async fn service(request: RequestBuilder, step: Step) -> Result<Value> {
    // Never replay an authorization code or a potentially rotated refresh
    // token. Only repeat a request after Microsoft has issued the session.
    let retry = match step {
        Step::Browser | Step::Microsoft | Step::Refresh => None,
        _ => request.try_clone(),
    };
    match (send(request, step).await, retry) {
        (Err(e), Some(request)) if e.is::<Temporary>() => {
            tokio::time::sleep(Duration::from_millis(650)).await;
            send(request, step).await
        }
        (result, _) => result,
    }
}

async fn send(request: RequestBuilder, step: Step) -> Result<Value> {
    let response = request
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| {
            Temporary(if error.is_timeout() {
                format!("{} не ответил вовремя. Повторите вход", step.label())
            } else {
                format!(
                    "Нет связи с сервисом «{}». Проверьте подключение к интернету",
                    step.label()
                )
            })
        })?;
    let status = response.status();
    let body = response.json::<Value>().await;
    if !status.is_success() {
        return Err(step.failure(status, &body.unwrap_or(Value::Null)));
    }
    body.map_err(|_| anyhow::anyhow!("{} — ответ не распознан", step.label()))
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

async fn minecraft(
    http: &Client,
    services: &Endpoints<'_>,
    token: &str,
    mut step: impl FnMut(Step),
) -> Result<Account> {
    step(Step::Xbox);
    let xbox = service(
        http.post(services.xbox).json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        })),
        Step::Xbox,
    )
    .await?;
    step(Step::Xsts);
    let xsts = service(
        http.post(services.xsts).json(&json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [field(&xbox, "/Token")?]},
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        })),
        Step::Xsts,
    )
    .await?;
    let user = field(&xsts, "/DisplayClaims/xui/0/uhs")?;
    let identity = format!("XBL3.0 x={user};{}", field(&xsts, "/Token")?);
    let base = services.minecraft;
    step(Step::Minecraft);
    // Include time spent fetching entitlements and the profile in the token's lifetime.
    let issued = Instant::now();
    let session = service(
        http.post(format!("{base}/authentication/login_with_xbox"))
            .json(&json!({"identityToken": identity})),
        Step::Minecraft,
    )
    .await?;
    let access = field(&session, "/access_token")?;
    step(Step::License);
    let rights = service(
        http.get(format!("{base}/entitlements/mcstore"))
            .bearer_auth(access),
        Step::License,
    )
    .await?;
    ensure!(
        rights["items"].is_array(),
        "Не удалось прочитать список прав на игру"
    );
    ensure!(
        entitled(&rights),
        "Для этого аккаунта не подтверждено право на Minecraft Java Edition"
    );
    step(Step::Profile);
    let profile = service(
        http.get(format!("{base}/minecraft/profile"))
            .bearer_auth(access),
        Step::Profile,
    )
    .await?;
    let uuid = uuid::Uuid::parse_str(field(&profile, "/id")?)
        .map_err(|_| anyhow::anyhow!("Minecraft вернул некорректный ID профиля"))?
        .simple()
        .to_string();
    let xuid = xsts
        .pointer("/DisplayClaims/xui/0/xid")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(Account {
        name: field(&profile, "/name")?.into(),
        skin: active_skin(&profile),
        uuid,
        xuid: xuid.into(),
        access: access.into(),
        expires: issued
            + Duration::from_secs(session["expires_in"].as_u64().unwrap_or(3600).min(86400)),
    })
}

#[cfg(test)]
mod tests;
