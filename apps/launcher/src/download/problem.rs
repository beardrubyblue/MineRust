//! An allowlist of transfer and filesystem errors that can enter diagnostics.
//! Messages carry numeric status codes and sizes, never URLs, paths or OS text.
use super::format_size;
use std::{fmt, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Space { required: u64, free: u64 },
    Full,
    Busy,
    Denied,
    Network,
    Timeout,
    Http(u16),
    Checksum,
}

impl Problem {
    pub fn identify(error: &anyhow::Error) -> Option<Self> {
        if let Some(problem) = error.downcast_ref::<Self>() {
            return Some(*problem);
        }
        if let Some(request) = error.downcast_ref::<reqwest::Error>() {
            return Some(match request.status() {
                Some(status) => Self::Http(status.as_u16()),
                None if request.is_timeout() => Self::Timeout,
                None => Self::Network,
            });
        }
        let io = error.downcast_ref::<io::Error>()?;
        #[cfg(windows)]
        if matches!(io.raw_os_error(), Some(32 | 33)) {
            return Some(Self::Busy);
        }
        match io.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Some(Self::Full),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Some(Self::Denied)
            }
            io::ErrorKind::ResourceBusy => Some(Self::Busy),
            io::ErrorKind::UnexpectedEof => Some(Self::Network),
            _ => None,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Space { required, free } => write!(
                f, "Недостаточно места. Нужно {}, свободно {}. Освободите ещё {}",
                format_size(required), format_size(free), format_size(required.saturating_sub(free))),
            Self::Full => f.write_str("На диске закончилось место. Освободите место и продолжите установку."),
            Self::Busy => f.write_str("Файл занят. Закройте игру или программу, которая использует этот файл, и повторите установку."),
            Self::Denied => f.write_str("Нет доступа к файлам MineRust. Проверьте права на чтение и запись в папке лаунчера."),
            Self::Network => f.write_str("Загрузка прервана. Проверьте подключение и продолжите установку."),
            Self::Timeout => f.write_str("Сервер загрузки не ответил вовремя. Проверьте подключение и повторите попытку."),
            Self::Http(429) => f.write_str("Сервер ограничил число запросов (HTTP 429). Повторите установку позже."),
            Self::Http(code) => write!(f, "Сервер загрузки вернул HTTP {code}. Повторите установку позже."),
            Self::Checksum => f.write_str("Не совпала контрольная сумма. Повторите загрузку файла."),
        }
    }
}
impl std::error::Error for Problem {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_errors_keep_their_category_without_the_path() {
        for (kind, expected) in [
            (io::ErrorKind::StorageFull, Problem::Full),
            (io::ErrorKind::PermissionDenied, Problem::Denied),
            (io::ErrorKind::ResourceBusy, Problem::Busy),
        ] {
            let error =
                anyhow::Error::from(io::Error::new(kind, "private-data")).context("private-path");
            assert_eq!(Problem::identify(&error), Some(expected));
            assert!(!expected.to_string().contains("private"));
        }
        #[cfg(windows)]
        for code in [32, 33] {
            let error = io::Error::from_raw_os_error(code).into();
            assert_eq!(Problem::identify(&error), Some(Problem::Busy));
        }
    }
}
