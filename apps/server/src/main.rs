mod auth;
mod config;
mod configuration;
mod connection;
mod crypto;
mod registry;
mod session;
#[cfg(test)]
mod tests;
mod world;

use auth::Sessions;
use connection::Server;
use std::{io, path::Path, sync::Arc};
use tokio::{net::TcpListener, sync::Semaphore};

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let registries = registry::Registries::load()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {}
        [arg] if arg == "--check-registries" => {
            registries.report();
            return Ok(());
        }
        [arg, x, z] if arg == "--dump-chunk" => {
            use std::io::Write;
            let parse = |s: &str| {
                s.parse().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "Нужны целые координаты чанка")
                })
            };
            let pos = world::ChunkPos {
                x: parse(x)?,
                z: parse(z)?,
            };
            return io::stdout().lock().write_all(&pos.packet(&registries)?);
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "minerust-server [--check-registries | --dump-chunk X Z]",
            ));
        }
    }
    let allowed = config::load(Path::new(config::PATH))?;
    let sessions = if allowed.is_empty() {
        println!("Вход закрыт · добавьте свой UUID в {}", config::PATH);
        None
    } else {
        println!("Проверка сессии Mojang · одно место · тестовая площадка");
        Some(Sessions::new(allowed).map_err(|_| io::Error::other("Не удалось настроить HTTPS"))?)
    };
    let server = Server::new(sessions, registries)?;
    println!("{}", server.registries);
    let listener = TcpListener::bind("127.0.0.1:25565").await?;
    println!(
        "MineRust · {} · Ctrl+C для остановки",
        listener.local_addr()?
    );
    serve(listener, server).await
}

async fn serve(listener: TcpListener, server: Server) -> io::Result<()> {
    let server = Arc::new(server);
    let slots = Arc::new(Semaphore::new(32));
    loop {
        let (mut stream, _) = listener.accept().await?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let server = server.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = server.handle(&mut stream).await {
                // A failed client only closes its own socket. Never log packet data.
                if e.kind() != io::ErrorKind::UnexpectedEof {
                    eprintln!("Соединение закрыто · {:?}", e.kind());
                }
            }
        });
    }
}
