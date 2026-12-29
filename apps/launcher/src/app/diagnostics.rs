//! Curated data for the existing Copy action. Never serialize App, errors,
//! settings, account fields, Java paths or data read from on-disk logs.
use super::{App, catalog};
use crate::{download::format_size, java::Source};
use std::fmt::Write;

impl App {
    pub(super) fn diagnostic_report(&self) -> String {
        let mut out = format!(
            "MineRust {}  ·  {} {}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let id = &self.prefs.version;
        if id.len() <= 24 && catalog::supported_id(id) {
            let _ = writeln!(out, "Minecraft {id}");
        }
        if let Some(plan) = &self.plan {
            let source = match plan.java_source {
                Source::Managed { .. } => "MineRust",
                Source::Manual => "ручной выбор",
                Source::System(_) => "система",
            };
            let _ = writeln!(
                out,
                "Требуется Java {} x64  ·  Источник {source}",
                plan.version.java_version.major_version
            );
        }
        let limit = self.memory.limit(&self.prefs);
        let mode = if self.prefs.auto_memory {
            "авто"
        } else {
            "вручную"
        };
        let _ = writeln!(out, "Лимит Java {limit} ГБ ({mode})");
        if self.memory.total > 0 {
            let _ = writeln!(
                out,
                "ОЗУ {}  ·  Доступно {}",
                format_size(self.memory.total),
                format_size(self.memory.available)
            );
        }
        if let Some(usage) = self.usage {
            let _ = writeln!(out, "{}", usage.details());
        }
        if let Some(check) = self.library.checks.get(id) {
            let _ = writeln!(
                out,
                "Последняя проверка  ·  В кэше {}  ·  Для установки {} файлов  ·  Скачать {}  ·  Для записи {}",
                check.cached,
                check.missing,
                format_size(check.bytes),
                format_size(check.disk_bytes)
            );
        }
        out.push_str("\nСобытия сеанса\n");
        out.push_str(&self.journal.report());
        out
    }
}
