use crate::{
    auth::{Failure, Profile, Sessions},
    configuration::Configuration,
    crypto::{Encrypted, Keys},
    registry::Registries,
    session,
};
use minerust_protocol::{
    GAME_VERSION, PROTOCOL_VERSION,
    handshake::{self, Handshake, Intent},
    login,
    status::{self, Players, Status},
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);

struct Online {
    keys: Keys,
    sessions: Sessions,
}

// Admission ends the login deadline and returns the encrypted transport. The
// player permit stays live across Configuration and Play until this is dropped.
struct Admitted<'a> {
    stream: Encrypted<&'a mut TcpStream>,
    profile: Profile,
    _slot: SemaphorePermit<'a>,
}

pub struct Server {
    pub registries: Registries,
    configuration: Configuration,
    motd: &'static str,
    present: AtomicBool,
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
                "MineRust · Тестовая площадка · 1.21.1",
            ),
            None => (None, "MineRust · Проверка связи · Вход пока закрыт"),
        };
        Ok(Self {
            configuration: Configuration::new(&registries)?,
            registries,
            motd,
            present: AtomicBool::new(false),
            online,
            checking: Semaphore::new(4),
            player: Semaphore::new(1),
        })
    }

    pub async fn handle(&self, stream: &mut TcpStream) -> io::Result<()> {
        let hello = timeout(PROBE_TIMEOUT, handshake::read(stream)).await??;
        // Status accepts version -1 and stays available even if all login permits are busy.
        if hello.intent == Intent::Status {
            let online = u32::from(self.present.load(Ordering::Relaxed));
            let status = Status::new(self.motd, Players { online, max: 1 });
            return timeout(PROBE_TIMEOUT, status::respond(stream, &status)).await?;
        }
        stream.set_nodelay(true)?;
        if let Some(mut client) = timeout(LOGIN_TIMEOUT, self.login(stream, hello)).await??
            && let Some(settings) = self.configuration.run(&mut client.stream).await?
        {
            println!(
                "Play · Получен Finish Configuration от клиента · обзор {} чанка",
                settings.view_distance
            );
            session::run(
                &mut client.stream,
                &client.profile,
                &self.registries,
                settings.view_distance,
                &self.present,
            )
            .await?;
        }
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

    async fn login<'a>(
        &'a self,
        socket: &'a mut TcpStream,
        hello: Handshake,
    ) -> io::Result<Option<Admitted<'a>>> {
        if hello.intent == Intent::Transfer {
            login::disconnect(
                socket,
                "MineRust · Переход с другого сервера не поддерживается",
            )
            .await?;
            return Ok(None);
        }
        if hello.protocol_version != PROTOCOL_VERSION {
            login::disconnect(socket, &format!("Нужен Minecraft Java {GAME_VERSION}")).await?;
            return Ok(None);
        }
        let Ok(_checking) = self.checking.try_acquire() else {
            login::disconnect(socket, "MineRust · Слишком много попыток входа").await?;
            return Ok(None);
        };
        let start = timeout(PROBE_TIMEOUT, login::read_start(socket)).await??;
        let Some(online) = &self.online else {
            login::disconnect(socket, "MineRust · Вход пока закрыт").await?;
            return Ok(None);
        };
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
                login::disconnect(&mut stream, reason).await?;
                return Ok(None);
            }
        };
        // A permit belongs to this connection. Cancellation, EOF and every error drop it.
        let Ok(slot) = self.player.try_acquire() else {
            login::disconnect(&mut stream, "MineRust · Место уже занято").await?;
            return Ok(None);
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
        Ok(Some(Admitted {
            stream,
            profile,
            _slot: slot,
        }))
    }
}
