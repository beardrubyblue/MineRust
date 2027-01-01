#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod auth;
mod catalog;
#[cfg(windows)]
mod desktop;
mod download;
mod game;
mod installations;
#[cfg(windows)]
mod instance;
mod java;
mod journal;
mod memory;
mod settings;
mod storage;
mod updates;

use anyhow::{Context, Result};
use minerust_protocol::{PROTOCOL_VERSION, status};
use std::{env, io, net::SocketAddr, process::ExitCode, time::Duration};
use tokio::{net::TcpStream, time::timeout};

use std::path::Path;
use std::process::{Command, Stdio};

// Neither a Java probe, the game nor the updater needs a separate console.
// Callers opt in to capturing only the pipes they actually consume.
fn background_command(exe: &Path) -> Command {
    let mut child = Command::new(exe);
    child
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    child
}

fn main() -> ExitCode {
    // The updater checks the downloaded build before replacing the launcher.
    // This mode never opens the GUI or reads the player's profile.
    if env::args_os().nth(1).is_some_and(|s| s == "--check-build") {
        return if env::args_os().skip(2).eq([updates::CURRENT])
            && settings::Settings::default().validate().is_ok()
        {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let updating = cfg!(windows) && env::args_os().skip(1).eq(["--after-update"]);
    let returning = cfg!(windows) && env::args_os().nth(1).is_some_and(|s| s == "--after-game");
    if env::args_os().len() == 1 || updating || returning {
        #[cfg(windows)]
        let _owner = match if returning {
            instance::after_game()
        } else {
            instance::enter(updating)
        } {
            Ok(Some(owner)) => owner,
            Ok(None) => return ExitCode::SUCCESS,
            Err(_) => return ExitCode::FAILURE,
        };
        #[cfg(windows)]
        if returning {
            let mut ids = env::args_os().skip(2);
            let pid = ids.next().and_then(|v| v.to_str()?.parse().ok());
            let created = ids.next().and_then(|v| v.to_str()?.parse().ok());
            let (Some(pid), Some(created), None) = (pid, created, ids.next()) else {
                return ExitCode::FAILURE;
            };
            if !settings::data_root()
                .is_ok_and(|root| app::session::matches_game(&root, (pid, created)))
            {
                return ExitCode::SUCCESS;
            }
        }
        #[cfg(windows)]
        let _ = instance::sync_display_version();
        return match app::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("MineRust — {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        // The release GUI has no console. Reuse the invoking terminal for CLI commands.
        // SAFETY: the documented parent constant is valid and there are no pointers.
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Tokio");
    runtime.block_on(cli())
}

async fn preview(id: &str) -> Result<()> {
    let root = settings::data_root()?;
    let prefs = settings::Settings::load(&root)?;
    let http = download::client()?;
    let releases = catalog::releases(&http).await?;
    let release = releases
        .iter()
        .find(|r| r.id == id)
        .context("В каталоге нет подходящего выпуска")?;
    let plan = catalog::Catalog::new(&http, &root)
        .prepare(release, &prefs)
        .await?;
    println!(
        "{} официальных выпусков · Minecraft {} · Java {} · {} файлов (Java — {}) · {}",
        releases.len(),
        release,
        plan.version.java_version.major_version,
        plan.files.len(),
        plan.runtime_count,
        download::format_size(plan.size())
    );
    let estimate = download::inspect(&root, &plan.files, Default::default()).await?;
    println!(
        "В кэше {} · Скачать {} файлов ({}) · Нужно на диске {} · Свободно {}",
        estimate.cached,
        estimate.missing,
        download::format_size(estimate.bytes),
        download::format_size(estimate.disk_bytes),
        download::format_size(estimate.available)
    );
    estimate.check_space().map_err(Into::into)
}

async fn cli() -> ExitCode {
    let mut args = env::args().skip(1);
    let command = args.next();
    if command.as_deref() == Some("plan") && args.len() <= 1 {
        return match preview(&args.next().unwrap_or_else(|| "1.21.1".into())).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error:#}");
                ExitCode::FAILURE
            }
        };
    }
    if command.as_deref() != Some("status") || args.len() > 1 {
        eprintln!("minerust-launcher status [IP:порт] | plan [версия]");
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
