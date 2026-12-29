use crate::{
    auth::{Failure, Sessions},
    crypto::Keys,
    registry::Registries,
};
use minerust_protocol::{
    GAME_VERSION, PROTOCOL_VERSION, configuration,
    handshake::{self, Intent},
    login::{self, LoginStart},
    status::{self, Players, Status},
};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Semaphore,
    time::timeout,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);

struct Online {
    keys: Keys,
    sessions: Sessions,
}

pub struct Server {
    pub registries: Registries,
    status: Status,
    online: Option<Online>,
    checking: Semaphore,
    player: Semaphore,
}

impl Server {
    pub fn new(sessions: Option<Sessions>, registries: Registries) -> io::Result<Self> {
        let (online, motd) = match sessions {
            Some(sessions) => (
                Some(Online {
                    keys: Keys::generate()?,
                    sessions,
                }),
                "MineRust · Проверка входа · Мир ещё не готов",
            ),
            None => (None, "MineRust · Проверка связи · Вход пока закрыт"),
        };
        Ok(Self {
            registries,
            status: Status::new(motd, Players { online: 0, max: 1 }),
            online,
            checking: Semaphore::new(4),
            player: Semaphore::new(1),
        })
    }

    pub async fn handle(&self, stream: &mut TcpStream) -> io::Result<()> {
        let hello = timeout(PROBE_TIMEOUT, handshake::read(stream)).await??;
        // Status accepts version -1 and stays available even if all login permits are busy.
        if hello.intent == Intent::Status {
            return timeout(PROBE_TIMEOUT, status::respond(stream, &self.status)).await?;
        }
        stream.set_nodelay(true)?;
        let result = timeout(LOGIN_TIMEOUT, async {
            if hello.intent == Intent::Transfer {
                return login::disconnect(
                    stream,
                    "MineRust · Переход с другого сервера не поддерживается",
                )
                .await;
            }
            if hello.protocol_version != PROTOCOL_VERSION {
                return login::disconnect(stream, &format!("Нужен Minecraft Java {GAME_VERSION}"))
                    .await;
            }
            let Ok(_checking) = self.checking.try_acquire() else {
                return login::disconnect(stream, "MineRust · Слишком много попыток входа").await;
            };
            let start = timeout(PROBE_TIMEOUT, login::read_start(stream)).await??;
            match &self.online {
                Some(online) => self.login(stream, online, start).await,
                None => login::disconnect(stream, "MineRust · Вход пока закрыт").await,
            }
        })
        .await?;
        result?;
        // Closing with unread bytes can reset TCP and lose the disconnect reason.
        // Send FIN first, then drain a bounded amount of pipelined input.
        stream.shutdown().await?;
        let _ = timeout(
            Duration::from_millis(250),
            stream.read_exact(&mut [0; 1024]),
        )
        .await;
        Ok(())
    }

    async fn login(
        &self,
        socket: &mut TcpStream,
        online: &Online,
        start: LoginStart,
    ) -> io::Result<()> {
        let (mut stream, id) = online.keys.negotiate(socket).await?;
        let profile = match online.sessions.verify(&start, &id).await {
            Ok(profile) => profile,
            Err(error) => {
                let reason = match error {
                    Failure::Forbidden => "MineRust · Профиль не в списке доступа",
                    Failure::Unavailable => "MineRust · Сервис сессий Mojang недоступен",
                    Failure::Unverified | Failure::InvalidProfile => {
                        "MineRust · Сессия не подтверждена"
                    }
                };
                eprintln!("Login · {error:?}");
                return login::disconnect(&mut stream, reason).await;
            }
        };
        // A permit belongs to this connection. Cancellation, EOF and every error drop it.
        let Ok(_slot) = self.player.try_acquire() else {
            return login::disconnect(&mut stream, "MineRust · Место уже занято").await;
        };
        login::success(
            &mut stream,
            profile.id.as_u128(),
            &profile.name,
            &profile.properties,
        )
        .await?;
        login::read_acknowledged(&mut stream).await?;
        println!("Configuration · Профиль проверен, клиент подтвердил вход");
        configuration::disconnect(&mut stream, "MineRust · Вход подтверждён. Мир ещё не готов")
            .await
    }
}
