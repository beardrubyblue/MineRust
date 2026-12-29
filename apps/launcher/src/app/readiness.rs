//! A read-only snapshot. An inspection never executes Java or initiates sign-in.
use super::{Plan, Progress, catalog, download};
use crate::java::{Origin, Runtime};
use anyhow::Result;
use std::{path::Path, time::Duration};

#[derive(Clone, Debug)]
pub(super) enum Java {
    Compatible(String),
    Incompatible(String),
    Install,
    Missing,
    Unknown,
}

impl Java {
    fn inspect(exe: std::path::PathBuf, major: u32) -> Self {
        if !exe.is_file() {
            return Self::Missing;
        }
        let Some(runtime) = Runtime::read(exe, Origin::External) else {
            return Self::Unknown;
        };
        let label = format!("Java {} {}", runtime.version, runtime.arch);
        if runtime.compatible(Some(major)) {
            Self::Compatible(label)
        } else {
            Self::Incompatible(label)
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Report {
    pub files: download::Estimate,
    pub java: Java,
    pub major: u32,
    pub online: bool,
}

pub(super) async fn check(
    http: &reqwest::Client,
    root: &Path,
    plan: &Plan,
    progress: Progress,
) -> Result<Report> {
    let major = plan.version.java_version.major_version;
    let exe = plan.java.clone();
    // Only check the public catalog. A reachable catalog says nothing about
    // account entitlements or the application's access to Minecraft Services.
    let network = http
        .head(catalog::VERSIONS)
        .timeout(Duration::from_secs(5))
        .send();
    let (scan, network, java) = tokio::join!(
        download::inspect_plan(root, plan, progress),
        network,
        tokio::task::spawn_blocking(move || Java::inspect(exe, major)),
    );
    let (files, install) = scan?;
    let java = if install { Java::Install } else { java? };
    let online = network.is_ok_and(|response| response.status().is_success());
    Ok(Report {
        files,
        java,
        major,
        online,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::fs;

    #[test]
    fn migration_and_readiness_identify_local_java_without_executing_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("jdk/bin/server")).unwrap();
        fs::create_dir_all(root.join("jdk/lib")).unwrap();
        let exe = root.join("jdk/bin/java.exe");
        fs::write(&exe, b"broken").unwrap();
        assert!(matches!(Java::inspect(exe.clone(), 21), Java::Unknown));
        let mut pe = vec![0; 64];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 64;
        pe.extend_from_slice(b"PE\0\0\x64\x86");
        fs::write(&exe, &pe).unwrap();
        fs::write(root.join("jdk/bin/server/jvm.dll"), pe).unwrap();
        fs::write(root.join("jdk/lib/modules"), b"stub").unwrap();
        fs::write(
            root.join("jdk/release"),
            "JAVA_VERSION=\"17.0.12\"\nOS_ARCH=\"amd64\"\n",
        )
        .unwrap();
        assert!(
            matches!(Java::inspect(exe.clone(), 17), Java::Compatible(s) if s == "Java 17.0.12 x64")
        );
        assert!(matches!(
            Java::inspect(exe.clone(), 21),
            Java::Incompatible(_)
        ));
        let legacy = format!("java_path = '{}'\n", exe.display());
        fs::write(root.join("settings.toml"), &legacy).unwrap();
        let prefs = Settings::load(root).unwrap();
        assert!(prefs.java_for(21).is_empty());
        assert_eq!(prefs.java_for(17), exe.to_string_lossy());
        assert_eq!(
            fs::read_to_string(root.join("settings.toml")).unwrap(),
            legacy
        );
    }
}
