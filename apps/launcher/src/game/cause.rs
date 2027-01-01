//! Shared by the GUI process and its std-only Windows companion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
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

#[cfg(windows)]
pub fn drain(mut reader: impl std::io::Read) -> Cause {
    let mut cause = Cause::Unknown;
    let mut buf = [0; 8192 + 96];
    let mut keep = 0;
    while let Ok(n) = reader.read(&mut buf[keep..]) {
        if n == 0 {
            break;
        }
        let end = keep + n;
        cause = cause.max(Cause::detect(&buf[..end]));
        keep = end.min(96);
        buf.copy_within(end - keep..end, 0);
    }
    cause
}

#[cfg(windows)]
pub fn record(pid: u32, created: u64, code: u32, cause: Cause) -> [u8; 17] {
    let mut bytes = [0; 17];
    bytes[..4].copy_from_slice(&pid.to_le_bytes());
    bytes[4..12].copy_from_slice(&created.to_le_bytes());
    bytes[12..16].copy_from_slice(&code.to_le_bytes());
    bytes[16] = cause as u8;
    bytes
}

impl Cause {
    pub fn detect(bytes: &[u8]) -> Self {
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
}
