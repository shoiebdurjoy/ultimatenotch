//! The PC's health, as the companion watches it: a processor stuck near
//! full, memory almost full, the system drive almost full. Each is said only
//! when it lasts, and then not again for a while.

use serde::Serialize;

const CPU_LASTING_MS: u64 = 2 * 60_000;
const MEMORY_LASTING_MS: u64 = 60_000;
const DISK_LOW_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// The drive is read this often, not every tick.
const DISK_EVERY_MS: u64 = 10 * 60_000;
const QUIET_MS: u64 = 30 * 60_000;
const DISK_QUIET_MS: u64 = 12 * 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthKind {
    Cpu,
    Memory,
    Disk,
    Gpu,
}

/// Mirrors `CompanionHealth` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HealthAlert {
    pub kind: HealthKind,
    /// Percent for the processor and memory; whole gigabytes left for the drive.
    pub value: u64,
}

#[derive(Debug, Default)]
pub struct Health {
    /// The processor's (idle, total) times at the last look.
    cpu_times: Option<(u64, u64)>,
    cpu_high_since: Option<u64>,
    memory_high_since: Option<u64>,
    gpu_high_since: Option<u64>,
    said: [u64; 4],
    disk_read_at: u64,
}

impl Health {
    fn quiet(&self, kind: HealthKind, now: u64) -> bool {
        let wait = if kind == HealthKind::Disk {
            DISK_QUIET_MS
        } else {
            QUIET_MS
        };
        let last = self.said[kind as usize];
        last != 0 && now.saturating_sub(last) < wait
    }

    fn say(&mut self, kind: HealthKind, value: u64, now: u64) -> Option<HealthAlert> {
        if self.quiet(kind, now) {
            return None;
        }
        self.said[kind as usize] = now;
        Some(HealthAlert { kind, value })
    }

    /// The processor's cumulative (idle, total) times.
    pub fn cpu(&mut self, now: u64, times: (u64, u64), high: u32) -> Option<HealthAlert> {
        let previous = self.cpu_times.replace(times)?;
        let total = times.1.saturating_sub(previous.1);
        if total == 0 {
            return None;
        }
        let idle = times.0.saturating_sub(previous.0).min(total);
        let busy = 100 - idle * 100 / total;
        if busy < u64::from(high) {
            self.cpu_high_since = None;
            return None;
        }
        let since = *self.cpu_high_since.get_or_insert(now);
        if now.saturating_sub(since) < CPU_LASTING_MS {
            return None;
        }
        self.say(HealthKind::Cpu, busy, now)
    }

    /// Memory in use, in percent.
    pub fn memory(&mut self, now: u64, load: u32, high: u32) -> Option<HealthAlert> {
        if load < high {
            self.memory_high_since = None;
            return None;
        }
        let since = *self.memory_high_since.get_or_insert(now);
        if now.saturating_sub(since) < MEMORY_LASTING_MS {
            return None;
        }
        self.say(HealthKind::Memory, u64::from(load), now)
    }

    /// Graphics load in percent: said when it stays high as long as the processor's.
    pub fn gpu(&mut self, now: u64, load: u32, high: u32) -> Option<HealthAlert> {
        if load < high {
            self.gpu_high_since = None;
            return None;
        }
        let since = *self.gpu_high_since.get_or_insert(now);
        if now.saturating_sub(since) < CPU_LASTING_MS {
            return None;
        }
        self.say(HealthKind::Gpu, u64::from(load), now)
    }

    /// Whether the drive is due for a look.
    pub fn disk_due(&self, now: u64) -> bool {
        now.saturating_sub(self.disk_read_at) >= DISK_EVERY_MS
    }

    pub fn disk(&mut self, now: u64, free: u64) -> Option<HealthAlert> {
        self.disk_read_at = now;
        if free >= DISK_LOW_BYTES {
            return None;
        }
        self.say(HealthKind::Disk, free / (1024 * 1024 * 1024), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1000;

    #[test]
    fn says_a_busy_processor_only_when_it_lasts_then_rests() {
        let mut h = Health::default();
        // Total grows 100 per look, idle 2: 98% busy.
        let mut idle = 0;
        let mut total = 0;
        let mut said = Vec::new();
        for i in 0..20u64 {
            idle += 2;
            total += 100;
            if let Some(a) = h.cpu(i * 20 * S, (idle, total), 90) {
                said.push((i, a.value));
            }
        }
        assert_eq!(said.len(), 1);
        assert!(said[0].0 * 20 >= 120 + 20, "{said:?}");
        assert_eq!(said[0].1, 98);
    }

    #[test]
    fn a_calm_moment_resets_the_processor_watch() {
        let mut h = Health::default();
        h.cpu(0, (0, 0), 90);
        h.cpu(60 * S, (2, 100), 90);
        h.cpu(100 * S, (90, 200), 90);
        assert_eq!(h.cpu(130 * S, (92, 300), 90), None);
    }

    #[test]
    fn graphics_load_is_said_when_it_lasts() {
        let mut h = Health::default();
        assert_eq!(h.gpu(0, 97, 90), None);
        assert_eq!(h.gpu(60 * S, 50, 90), None);
        assert_eq!(h.gpu(70 * S, 97, 90), None);
        assert_eq!(h.gpu(200 * S, 97, 90).map(|a| a.value), Some(97));
        assert_eq!(h.gpu(260 * S, 97, 90), None);
    }

    #[test]
    fn memory_and_disk() {
        let mut h = Health::default();
        assert_eq!(h.memory(0, 95, 90), None);
        assert_eq!(h.memory(61 * S, 95, 90).map(|a| a.value), Some(95));
        assert_eq!(h.memory(120 * S, 95, 90), None);
        assert!(h.disk_due(DISK_EVERY_MS));
        assert_eq!(
            h.disk(DISK_EVERY_MS, 8 * 1024 * 1024 * 1024)
                .map(|a| a.value),
            Some(8)
        );
        assert!(!h.disk_due(DISK_EVERY_MS + 1));
        assert_eq!(h.disk(2 * DISK_EVERY_MS, 50 * 1024 * 1024 * 1024), None);
    }
}
