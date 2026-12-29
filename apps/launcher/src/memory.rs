//! Bound the Java heap, not the working set of the whole game.
use crate::settings::Settings;

const GIB: u64 = 1 << 30;

#[derive(Clone, Copy, Default)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

impl Memory {
    pub fn read() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::SystemInformation::{
                GlobalMemoryStatusEx, MEMORYSTATUSEX,
            };
            let mut status = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            // SAFETY: status is writable and its length matches the ABI.
            if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
                return Self {
                    total: status.ullTotalPhys,
                    available: status.ullAvailPhys,
                };
            }
        }
        Self::default()
    }

    pub fn recommended(self) -> u32 {
        if self.total == 0 {
            return 4;
        }
        // Round physical capacity to account for memory reserved by hardware.
        // Leave at least 1 GiB and one third of available RAM outside the heap
        // whenever possible. A vanilla game rarely needs more than 8 GiB.
        let target = (self.total + 2 * GIB) / (4 * GIB);
        let budget = self.available.saturating_sub(GIB.max(self.available / 3)) / GIB;
        target.min(budget).clamp(1, 8) as u32
    }

    pub fn limit(self, settings: &Settings) -> u32 {
        if settings.auto_memory {
            self.recommended()
        } else {
            settings.memory_gb
        }
    }

    pub fn warning(self, settings: &Settings) -> Option<&'static str> {
        if self.total == 0 {
            return Some("Не удалось узнать объём памяти. Автоматический лимит составит 4 ГБ.");
        }
        let heap = u64::from(self.limit(settings)) * GIB;
        if heap + GIB > self.available {
            Some("Сейчас мало свободной памяти. Закройте лишние программы перед запуском.")
        } else if heap > self.total / 2 {
            Some("Игра может занять больше половины памяти ПК. Рекомендуем снизить лимит.")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_limit_tracks_capacity_and_headroom_without_changing_manual_limit() {
        for (total, available, expected) in [
            (8, 6, 2),
            (16, 9, 4),
            (32, 20, 8),
            (64, 50, 8),
            (32, 3, 2),
            (16, 0, 1),
        ] {
            let ram = Memory {
                total: total * GIB - GIB / 4,
                available: available * GIB,
            };
            let mut prefs = Settings {
                memory_gb: 12,
                ..Default::default()
            };
            assert_eq!(ram.limit(&prefs), expected);
            prefs.auto_memory = false;
            assert_eq!(ram.limit(&prefs), 12);
            assert_eq!(ram.warning(&prefs).is_some(), available < 13 || total <= 16);
        }
        assert_eq!(Memory::default().recommended(), 4);
    }
}
