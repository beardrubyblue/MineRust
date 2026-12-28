use crate::{
    auth::Account,
    catalog::{Plan, allowed},
    settings::Settings,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::{Child, Command};

fn java(path: &Path) -> Command {
    let mut command = Command::new(path);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

pub async fn check_java(plan: &Plan) -> Result<()> {
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        java(&plan.java)
            .args(["-XshowSettings:properties", "-version"])
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Java не ответила за 15 секунд")?
    .context("Не удалось запустить java.exe")?;
    let text = String::from_utf8_lossy(&output.stderr);
    let version = plan.version.java_version.major_version;
    ensure!(
        output.status.success()
            && text
                .lines()
                .any(|s| s.trim() == format!("java.specification.version = {version}"))
            && text.lines().any(|s| s.trim() == "sun.arch.data.model = 64"),
        "Требуется Java {version} x64. Очистите путь Java для автоматической установки"
    );
    Ok(())
}

fn arguments(input: &[Value], variables: &[(&str, &str)]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for arg in input {
        if !allowed(arg.get("rules"))? {
            continue;
        }
        let value = arg.get("value").unwrap_or(arg);
        let tokens = value
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(value));
        for token in tokens {
            let mut raw = token.as_str().context("Неверный аргумент запуска")?;
            let mut result = String::new();
            while let Some((before, tail)) = raw.split_once("${") {
                result.push_str(before);
                let (name, rest) = tail
                    .split_once('}')
                    .context("Неверная подстановка в манифесте")?;
                let Some((_, replacement)) = variables.iter().find(|(k, _)| *k == name) else {
                    bail!("Неизвестный параметр запуска")
                };
                result.push_str(replacement);
                raw = rest;
            }
            result.push_str(raw);
            out.push(result);
        }
    }
    Ok(out)
}

pub async fn start(plan: &Plan, prefs: &Settings, account: &Account) -> Result<Child> {
    ensure!(
        cfg!(all(target_os = "windows", target_arch = "x86_64")),
        "Игру можно запустить на Windows x64"
    );
    check_java(plan).await?;
    ensure!(!account.needs_refresh(), "Обновите вход перед запуском");
    let game = plan.game_dir.to_string_lossy();
    let natives = plan
        .game_dir
        .parent()
        .context("Нет каталога версии")?
        .join("natives");
    tokio::fs::create_dir_all(&plan.game_dir).await?;
    tokio::fs::create_dir_all(&natives).await?;
    let natives = natives.to_string_lossy();
    let classpath = std::env::join_paths(&plan.classpath)?
        .into_string()
        .map_err(|_| anyhow::anyhow!("Неверный путь к игре"))?;
    let jvm = arguments(
        &plan.version.arguments.jvm,
        &[
            ("natives_directory", &natives),
            ("launcher_name", "MineRust"),
            ("launcher_version", env!("CARGO_PKG_VERSION")),
            ("classpath", &classpath),
        ],
    )?;
    let args = arguments(
        &plan.version.arguments.game,
        &[
            ("auth_player_name", &account.name),
            ("version_name", &plan.version.id),
            ("game_directory", &game),
            ("assets_root", &plan.assets_dir.to_string_lossy()),
            ("assets_index_name", &plan.asset_id),
            ("auth_uuid", &account.uuid),
            ("auth_access_token", &account.access),
            ("clientid", &prefs.client_id),
            ("auth_xuid", &account.xuid),
            ("user_type", "msa"),
            ("version_type", "release"),
        ],
    )?;
    // Never log Command or its arguments. The official client receives an access token.
    let mut command = java(&plan.java);
    command
        .current_dir(&plan.game_dir)
        .arg(format!("-Xmx{}G", prefs.memory_gb))
        .args(jvm);
    if let Some(log) = &plan.log_argument {
        command.arg(log);
    }
    command
        .arg(&plan.version.main_class)
        .args(args)
        .spawn()
        .context("Не удалось запустить Minecraft")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Downloads a real Mojang Java runtime to a temporary directory"]
    async fn install_and_verify_java() {
        use crate::{catalog, download};
        let http = download::client().unwrap();
        let root = tempfile::Builder::new()
            .prefix("MineRust проверка Java ")
            .tempdir()
            .unwrap();
        let releases = catalog::releases(&http).await.unwrap();
        let release = releases.iter().find(|r| r.id == "1.21.1").unwrap();
        let plan = catalog::prepare(&http, root.path(), release, "")
            .await
            .unwrap();
        let runtime = &plan.files[..plan.runtime_count];
        assert!(!runtime.is_empty());
        download::install(&http, root.path(), runtime, Default::default())
            .await
            .unwrap();
        check_java(&plan).await.unwrap();
        let cached = download::inspect(root.path(), runtime, Default::default())
            .await
            .unwrap();
        assert_eq!((cached.missing, cached.bytes), (0, 0));
        tokio::fs::write(&plan.java, b"corrupt").await.unwrap();
        let repair = download::inspect(root.path(), runtime, Default::default())
            .await
            .unwrap();
        assert_eq!(repair.missing, 1);
        assert_eq!(
            repair.bytes,
            runtime
                .iter()
                .find(|f| f.path == plan.java)
                .unwrap()
                .source
                .size
        );
        download::install(&http, root.path(), runtime, Default::default())
            .await
            .unwrap();
        check_java(&plan).await.unwrap();
    }
    use serde_json::json;
    #[test]
    fn keeps_paths_intact_and_skips_optional_features() {
        let args=arguments(&[json!("--gameDir"),json!("${dir}"),json!({"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"}),
            json!({"rules":[{"action":"allow","os":{"name":"windows"}}],"value":["-cp","${cp}"]})],
            &[("dir",r"C:\Папка игры"),("cp","a.jar;b.jar")]).unwrap();
        assert_eq!(args, ["--gameDir", r"C:\Папка игры", "-cp", "a.jar;b.jar"]);
        assert!(arguments(&[json!("${missing}")], &[]).is_err());
    }
}
