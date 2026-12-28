use minerust_protocol::{PROTOCOL_VERSION, status};
use std::{env, io, net::SocketAddr, process::ExitCode, time::Duration};
use tokio::{net::TcpStream, time::timeout};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("status") || args.len() > 1 {
        eprintln!("Команда для проверки связи — minerust-launcher status [IP:порт]");
        return ExitCode::from(2);
    }
    let address = args.next().unwrap_or_else(|| "127.0.0.1:25565".into());
    let Ok(addr) = address.parse::<SocketAddr>() else {
        eprintln!("Укажите IP и порт, например 127.0.0.1:25565");
        return ExitCode::from(2);
    };
    match timeout(Duration::from_secs(5), check(addr)).await {
        Ok(Ok(())) => return ExitCode::SUCCESS,
        Ok(Err(err)) => eprintln!("Ошибка при проверке {addr} — {err}"),
        Err(_) => eprintln!("Сервер {addr} не ответил за 5 секунд"),
    }
    ExitCode::FAILURE
}

async fn check(addr: SocketAddr) -> io::Result<()> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    let (info, elapsed) = status::query(&mut stream, &addr.ip().to_string(), addr.port()).await?;
    println!(
        "{addr} · Java Edition {:?} · Протокол {} · {:.1} мс",
        info.version.name,
        info.version.protocol,
        elapsed.as_secs_f64() * 1000.0,
    );
    if let Some(players) = info.players {
        println!("Игроки {}/{}", players.online, players.max);
    }
    if let Some(motd) = info
        .description
        .as_str()
        .or_else(|| info.description["text"].as_str())
    {
        println!("{motd:?}");
    }
    if info.version.protocol != PROTOCOL_VERSION {
        return Err(io::Error::other(format!(
            "ожидался протокол {PROTOCOL_VERSION}"
        )));
    }
    Ok(())
}
