pub(crate) mod cause;
mod diagnosis;
mod startup;
#[cfg(any(test, windows))]
pub(crate) use cause::Cause;
pub use diagnosis::{Failure, monitor};
#[cfg(all(test, windows))]
pub(crate) use startup::waiting_child;
pub use startup::{Decision, Event};

use crate::{
    auth::Account,
    catalog::{Plan, allowed},
    settings::Settings,
};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
};

fn java(path: &Path) -> Command {
    crate::background_command(path).into()
}

pub async fn check_java(plan: &Plan) -> Result<(), Failure> {
    probe_java(&plan.java, plan.version.java_version.major_version).await
}

pub async fn probe_java(exe: &Path, expected: u32) -> Result<(), Failure> {
    let mut child = java(exe)
        .args(["-XshowSettings:properties", "-version"])
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Failure::from_io(e, Failure::JavaProbe))?;
    tokio::time::timeout(Duration::from_secs(15), async {
        const LIMIT: u64 = 128 * 1024;
        let mut bytes = vec![];
        child
            .stderr
            .take()
            .ok_or(Failure::JavaProbe)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| Failure::JavaProbe)?;
        if bytes.len() as u64 > LIMIT
            || !child
                .wait()
                .await
                .map_err(|_| Failure::JavaProbe)?
                .success()
        {
            return Err(Failure::JavaProbe);
        }
        validate_java(&bytes, expected)
    })
    .await
    .map_err(|_| Failure::JavaTimeout)?
}

fn validate_java(bytes: &[u8], expected: u32) -> Result<(), Failure> {
    let text = String::from_utf8_lossy(bytes);
    let property = |key| {
        text.lines().find_map(|s| {
            let (name, value) = s.split_once('=')?;
            (name.trim() == key).then(|| value.trim())
        })
    };
    let v = property("java.specification.version").ok_or(Failure::JavaProbe)?;
    let actual = v
        .strip_prefix("1.")
        .unwrap_or(v)
        .parse::<u32>()
        .map_err(|_| Failure::JavaProbe)?;
    if actual != expected {
        return Err(Failure::JavaVersion { actual, expected });
    }
    if property("sun.arch.data.model") != Some("64")
        || !matches!(property("os.arch"), Some("amd64" | "x86_64" | "x64"))
    {
        return Err(Failure::JavaArchitecture);
    }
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

pub type Output = (std::io::PipeWriter, std::io::PipeWriter);

pub async fn start(
    plan: &Plan,
    prefs: &Settings,
    account: &Account,
    output: Option<Output>,
) -> Result<Child, Failure> {
    if !cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        return Err(Failure::Spawn);
    }
    if account.needs_refresh() {
        return Err(Failure::Session);
    }
    let natives = plan
        .game_dir
        .parent()
        .ok_or(Failure::Directory)?
        .join("natives");
    for dir in [&plan.game_dir, &natives] {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|_| Failure::Directory)?;
    }
    let mut command = command(plan, prefs, account, &natives).map_err(|_| Failure::Arguments)?;
    if let Some((writer, err)) = output {
        return command
            .stdout(writer)
            .stderr(err)
            .spawn()
            .map_err(|e| Failure::from_io(e, Failure::Spawn));
    }
    spawn(&mut command)
}

fn spawn(command: &mut Command) -> Result<Child, Failure> {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::from_io(e, Failure::Spawn))
}

fn command(plan: &Plan, prefs: &Settings, account: &Account, natives: &Path) -> Result<Command> {
    let game = plan.game_dir.to_string_lossy();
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
    command.arg(&plan.version.main_class).args(args);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "Checks JVM arguments against Mojang manifests without starting Minecraft"]
    async fn official_release_arguments_are_complete_for_java_21_and_17() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Мои игры");
        let http = crate::download::client().unwrap();
        let releases = crate::catalog::releases(&http).await.unwrap();
        let catalog = crate::catalog::Catalog::new(&http, &root);
        let account = Account::fixture();
        for (id, major) in [("1.21.1", 21), ("1.20.1", 17)] {
            let release = releases.iter().find(|r| r.id == id).unwrap();
            let plan = catalog
                .prepare(release, &Settings::default())
                .await
                .unwrap();
            let prefs = Settings {
                version: id.into(),
                client_id: "test-client".into(),
                ..Default::default()
            };
            let natives = plan.game_dir.parent().unwrap().join("natives");
            let process = command(&plan, &prefs, &account, &natives).unwrap();
            let cmd = process.as_std();
            assert_eq!(plan.version.java_version.major_version, major);
            assert_eq!(cmd.get_current_dir(), Some(plan.game_dir.as_path()));
            let args = cmd
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect::<Vec<_>>();
            assert!(args.contains(&plan.version.main_class.as_str()));
            assert!(args.contains(&"-Xmx4G") && !args.contains(&"--demo"));
            assert!(!args.iter().any(|a| a.contains("${")));
            let value = |arg: &str| args.windows(2).find(|p| p[0] == arg).unwrap()[1];
            assert_eq!(value("--version"), id);
            assert_eq!(value("--gameDir"), plan.game_dir.to_str().unwrap());
            assert_eq!(value("--assetsDir"), plan.assets_dir.to_str().unwrap());
            assert_eq!(value("--accessToken"), account.access);
            assert_eq!(value("--uuid"), account.uuid);
            assert_eq!(value("--username"), account.name);
            assert_eq!(
                std::env::split_paths(value("-cp")).collect::<Vec<_>>(),
                plan.classpath
            );
        }
        assert!(!root.exists());
    }
    #[test]
    fn validates_java_without_echoing_its_output() {
        let value = |v, bits| {
            format!(
                "user.home = sensitive\r\n java.specification.version = {v}\r\n sun.arch.data.model = {bits} \r\n os.arch = amd64\r\n"
            )
        };
        assert!(validate_java(value("21", 64).as_bytes(), 21).is_ok());
        assert_eq!(
            validate_java(value("21", 64).replace("amd64", "aarch64").as_bytes(), 21),
            Err(Failure::JavaArchitecture)
        );
        assert_eq!(
            validate_java(value("17", 64).as_bytes(), 21),
            Err(Failure::JavaVersion {
                actual: 17,
                expected: 21
            })
        );
        assert_eq!(
            validate_java(value("1.8", 64).as_bytes(), 21),
            Err(Failure::JavaVersion {
                actual: 8,
                expected: 21
            })
        );
        assert_eq!(
            validate_java(value("21", 32).as_bytes(), 21),
            Err(Failure::JavaArchitecture)
        );
        assert_eq!(
            validate_java(value("bad", 64).as_bytes(), 21),
            Err(Failure::JavaProbe)
        );
        assert_eq!(validate_java(b"not a runtime", 21), Err(Failure::JavaProbe));
    }

    #[tokio::test]
    async fn drains_both_pipes_and_reports_only_an_exit_code_and_category() {
        // The helper is this test executable. No shell, account, game or external Java.
        const CHILD: &str = "MINERUST_TEST_PIPE_WRITER";
        if std::env::var_os(CHILD).is_some() {
            use std::io::Write;
            let data = [b'x'; 200_000];
            std::io::stdout().write_all(&data).unwrap();
            std::io::stderr().write_all(&data).unwrap();
            eprintln!("--accessToken private-marker user@example.invalid");
            println!("java.lang.OutOfMemoryError: Java heap space");
            std::process::exit(42);
        }
        let mut command = java(&std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "game::tests::drains_both_pipes_and_reports_only_an_exit_code_and_category",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .kill_on_drop(true);
        let child = spawn(&mut command).unwrap();
        let outcome = tokio::time::timeout(
            Duration::from_secs(15),
            monitor(child, tokio::sync::mpsc::channel(1).1, |_| {}),
        )
        .await
        .unwrap();
        assert_eq!(
            outcome,
            Err(Failure::Exit {
                code: Some(42),
                cause: Cause::Heap
            })
        );
        let message = outcome.unwrap_err().to_string();
        assert!(message.contains("42"));
        assert!(!message.contains("private-marker") && !message.contains("user@"));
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
