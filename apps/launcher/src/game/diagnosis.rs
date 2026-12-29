//! The child's console is untrusted. Only these categories and an exit code
//! cross the process boundary into the UI and launcher log.
use std::{fmt, io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Child,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    #[default]
    Unknown,
    Libraries,
    Version,
    Graphics,
    Access,
    Locked,
    Disk,
    Memory,
    Heap,
}

impl Cause {
    fn detect(bytes: &[u8]) -> Self {
        let s = String::from_utf8_lossy(bytes);
        if s.contains("Java heap space") || s.contains("GC overhead limit exceeded") {
            Self::Heap
        } else if [
            "Could not reserve enough space",
            "Invalid maximum heap size",
            "There is insufficient memory",
            "Native memory allocation",
            "java.lang.OutOfMemoryError",
        ]
        .iter()
        .any(|needle| s.contains(needle))
        {
            Self::Memory
        } else if [
            "There is not enough space on the disk",
            "No space left on device",
            "Недостаточно места на диске",
            "На диске недостаточно места",
        ]
        .iter()
        .any(|needle| s.contains(needle))
        {
            Self::Disk
        } else if [
            "java.nio.channels.OverlappingFileLockException",
            "because it is being used by another process",
            "занят другим процессом",
        ]
        .iter()
        .any(|needle| s.contains(needle))
        {
            Self::Locked
        } else if s.contains("java.nio.file.AccessDeniedException") {
            Self::Access
        } else if [
            "GLFW error 65542",
            "GLFW error 65543",
            "Pixel format not accelerated",
            "WGL: The driver does not appear to support OpenGL",
        ]
        .iter()
        .any(|needle| s.contains(needle))
        {
            Self::Graphics
        } else if s.contains("UnsupportedClassVersionError") {
            Self::Version
        } else if [
            "Could not find or load main class",
            "NoClassDefFoundError",
            "UnsatisfiedLinkError",
            "Invalid or corrupt jarfile",
            "ClassNotFoundException",
        ]
        .iter()
        .any(|needle| s.contains(needle))
        {
            Self::Libraries
        } else {
            Self::Unknown
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Heap => {
                "Игре не хватило памяти. Увеличьте лимит в настройках, если есть свободная память."
            }
            Self::Memory => {
                "Java не смогла выделить память. Закройте лишние программы или уменьшите лимит в настройках."
            }
            Self::Graphics => "Возможна ошибка OpenGL. Проверьте драйвер видеокарты.",
            Self::Disk => "Не хватает места на диске. Освободите место перед повторным запуском.",
            Self::Locked => "Файл игры занят. Закройте второй экземпляр игры и повторите запуск.",
            Self::Access => "Игра не получила доступ к файлу. Проверьте права на папку игры.",
            Self::Version => "Игра несовместима с этой Java. Включите автоматический выбор Java.",
            Self::Libraries => {
                "Возможна ошибка клиента или библиотек. В разделе «Версии» нажмите «Проверить файлы» и восстановите версию."
            }
            Self::Unknown => {
                "Причину определить не удалось. Проверьте файлы игры и настройки Java."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    JavaMissing,
    JavaDenied,
    JavaProbe,
    JavaTimeout,
    JavaVersion { expected: u32, actual: u32 },
    JavaArchitecture,
    Session,
    Directory,
    Arguments,
    Spawn,
    Wait,
    Stopped,
    Exit { code: Option<i32>, cause: Cause },
}

impl Failure {
    pub fn check_runtime(self) -> bool {
        matches!(
            self,
            Self::JavaMissing
                | Self::JavaDenied
                | Self::JavaProbe
                | Self::JavaTimeout
                | Self::JavaVersion { .. }
                | Self::JavaArchitecture
                | Self::Spawn
                | Self::Exit {
                    cause: Cause::Version,
                    ..
                }
        )
    }

    pub fn check_settings(self) -> bool {
        self.check_runtime()
            || matches!(
                self,
                Self::Exit {
                    cause: Cause::Heap | Cause::Memory,
                    ..
                }
            )
    }

    pub fn check_files(self) -> bool {
        matches!(
            self,
            Self::Arguments
                | Self::Exit {
                    cause: Cause::Libraries | Cause::Unknown,
                    ..
                }
        )
    }

    pub(super) fn from_io(error: io::Error, fallback: Self) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::JavaMissing,
            io::ErrorKind::PermissionDenied => Self::JavaDenied,
            _ => fallback,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::JavaMissing => f.write_str("Java не найдена. Проверьте путь к java.exe или включите автоматический выбор."),
            Self::JavaDenied => f.write_str("Нет разрешения на запуск Java. Проверьте доступ к java.exe."),
            Self::JavaProbe => f.write_str("Не удалось проверить Java. В настройках выберите рабочий java.exe или автоматический режим."),
            Self::JavaTimeout => f.write_str("Java не ответила за 15 секунд. Проверьте выбранный java.exe."),
            Self::JavaVersion { expected, actual } => write!(f, "Выбрана Java {actual}. Нужна Java {expected} x64. Включите автоматический выбор в настройках."),
            Self::JavaArchitecture => f.write_str("Требуется 64-разрядная Java для x64. Включите автоматический выбор в настройках."),
            Self::Session => f.write_str("Сессия истекла во время установки. Нажмите «Играть» для обновления входа."),
            Self::Directory => f.write_str("Не удалось подготовить папку игры. Проверьте права на запись и свободное место."),
            Self::Arguments => f.write_str("Не удалось подготовить параметры запуска. Обновите каталог и проверьте файлы."),
            Self::Spawn => f.write_str("Не удалось запустить процесс игры. Проверьте выбранную Java и путь к игре."),
            Self::Stopped => f.write_str("Запуск игры остановлен."),
            Self::Wait => f.write_str("Не удалось получить код завершения игры. Убедитесь, что она закрыта."),
            Self::Exit { code, cause } => {
                match code {
                    Some(c) if c < 0 => write!(f, "Игра завершилась с кодом 0x{:08X}. ", c as u32)?,
                    Some(c) => write!(f, "Игра завершилась с кодом {c}. ")?,
                    None => f.write_str("Процесс игры прерван. ")?,
                }
                f.write_str(cause.hint())
            }
        }
    }
}
impl std::error::Error for Failure {}

// Drain both pipes even on successful runs. Do not accumulate whole lines,
// which may contain secrets, non-UTF8 data or megabytes without a newline.
async fn read_pipe(mut pipe: impl AsyncRead + Unpin) -> Cause {
    const OVERLAP: usize = 96;
    let mut buffer = [0; 8192 + OVERLAP];
    let mut keep = 0;
    let mut cause = Cause::Unknown;
    while let Ok(n) = pipe.read(&mut buffer[keep..]).await {
        if n == 0 {
            break;
        }
        let end = keep + n;
        cause = cause.max(Cause::detect(&buffer[..end]));
        keep = end.min(OVERLAP);
        buffer.copy_within(end - keep..end, 0);
    }
    cause
}

pub async fn monitor(
    mut child: Child,
    control: tokio::sync::mpsc::Receiver<super::Decision>,
    report: impl FnMut(super::Event),
) -> Result<(), Failure> {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut drain = std::pin::pin!(async {
        let (out, err) = tokio::join!(
            async {
                if let Some(p) = stdout {
                    read_pipe(p).await
                } else {
                    Cause::Unknown
                }
            },
            async {
                if let Some(p) = stderr {
                    read_pipe(p).await
                } else {
                    Cause::Unknown
                }
            },
        );
        out.max(err)
    });
    let mut wait = std::pin::pin!(super::startup::wait(&mut child, control, report));
    let (exit, cause) = tokio::select! {
        status = &mut wait => {
            // A descendant may inherit a writer after Java exits.
            let cause = tokio::time::timeout(Duration::from_secs(1), &mut drain).await.unwrap_or_default();
            (status, cause)
        }
        cause = &mut drain => (wait.await, cause),
    };
    let status = exit?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Exit {
            code: status.code(),
            cause,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recognizes_split_messages_without_retaining_private_console_text() {
        for (msg, cause) in [
            (
                "Could not reserve enough space for object heap",
                Cause::Memory,
            ),
            ("java.lang.OutOfMemoryError: Java heap space", Cause::Heap),
            ("UnsupportedClassVersionError", Cause::Version),
            ("NoClassDefFoundError", Cause::Libraries),
            ("GLFW error 65542", Cause::Graphics),
            ("No space left on device", Cause::Disk),
            ("Недостаточно места на диске", Cause::Disk),
            (
                "java.nio.channels.OverlappingFileLockException",
                Cause::Locked,
            ),
            ("java.nio.file.AccessDeniedException", Cause::Access),
            ("unexpected output", Cause::Unknown),
        ] {
            let mut raw = vec![0xff; 8192 + 96 - 5];
            raw.extend_from_slice(msg.as_bytes());
            raw.extend_from_slice(b"private-marker --accessToken");
            assert_eq!(read_pipe(&raw[..]).await, cause);
            let text = Failure::Exit {
                code: Some(-1073741819),
                cause,
            }
            .to_string();
            assert!(text.contains("0xC0000005"));
            assert!(!text.contains("private-marker") && !text.contains(msg));
        }
    }
}
