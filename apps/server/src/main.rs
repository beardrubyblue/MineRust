use minerust_protocol::status::{self, Players, Status};
use std::{io, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    // Keep the prototype local until online login and admission checks exist.
    let listener = TcpListener::bind("127.0.0.1:25565").await?;
    let status = Arc::new(Status::new(
        "MineRust · Проверка связи · Вход пока закрыт",
        Players { online: 0, max: 1 },
    ));
    let slots = Arc::new(Semaphore::new(32));
    println!(
        "MineRust · {} · Только статус · Ctrl+C для остановки",
        listener.local_addr()?
    );

    loop {
        let (mut stream, _) = listener.accept().await?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let status = status.clone();
        tokio::spawn(async move {
            let _permit = permit;
            // Timeout, malformed handshake or a login attempt only close this socket.
            let _ = timeout(
                Duration::from_secs(5),
                status::respond(&mut stream, &status),
            )
            .await;
        });
    }
}
