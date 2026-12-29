use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Preparing,
    ValidatingJava,
    Checking {
        checked: usize,
        total: usize,
    },
    Downloading {
        received: u64,
        bytes: u64,
        finished: usize,
        files: usize,
    },
    Ready,
}

#[derive(Default, Debug)]
struct State {
    stage: Stage,
    samples: VecDeque<(Instant, u64)>,
}

impl State {
    fn reset_speed(&mut self, now: Instant) {
        self.samples.clear();
        if let Stage::Downloading { received, .. } = self.stage {
            self.samples.push_back((now, received));
        }
    }

    // Sample all concurrent requests together. A pause, a retry rollback or
    // the Java probe starts a fresh window so old idle time cannot skew ETA.
    fn record(&mut self, bytes: u64, now: Instant) {
        let Stage::Downloading { received, .. } = &mut self.stage else {
            return;
        };
        *received += bytes;
        if self
            .samples
            .back()
            .is_some_and(|(t, _)| now.duration_since(*t) < Duration::from_millis(250))
        {
            return;
        }
        self.samples.push_back((now, *received));
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(5))
        {
            self.samples.pop_front();
        }
    }

    fn speed(&self, now: Instant) -> Option<u64> {
        let Stage::Downloading { received, .. } = self.stage else {
            return None;
        };
        let &(start, base) = self.samples.front()?;
        let &(last, _) = self.samples.back()?;
        let elapsed = now.duration_since(start);
        if elapsed < Duration::from_millis(500) || now.duration_since(last) > Duration::from_secs(3)
        {
            return None;
        }
        let rate = (received.saturating_sub(base) as f64 / elapsed.as_secs_f64()).round() as u64;
        (rate > 0).then_some(rate)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Transfer {
    pub received: u64,
    pub bytes: u64,
    pub files: usize,
    pub finished: usize,
    pub paused: bool,
    pub speed: Option<u64>,
}

impl Transfer {
    pub fn fraction(self) -> f32 {
        if self.finished == self.files {
            return 1.;
        }
        let fraction = if self.bytes > 0 {
            self.received as f32 / self.bytes as f32
        } else {
            self.finished as f32 / self.files.max(1) as f32
        };
        fraction.min(0.99)
    }

    pub fn eta(self) -> Option<u64> {
        let left = self.bytes.checked_sub(self.received)?;
        if left == 0 {
            return None;
        }
        Some(left.div_ceil(self.speed.filter(|rate| *rate > 0)?))
    }
}

// Each operation has its own gate. No mutex is held across an await.
#[derive(Clone, Debug)]
pub struct Progress {
    state: Arc<Mutex<State>>,
    paused: watch::Sender<bool>,
    retry: watch::Sender<()>,
    waiting: Arc<AtomicUsize>,
    limiter: Option<Arc<Limiter>>,
}

#[derive(Debug)]
struct Limiter {
    bytes_per_second: u64,
    next: Mutex<tokio::time::Instant>,
}

struct Waiting<'a>(&'a AtomicUsize);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            paused: watch::channel(false).0,
            retry: watch::channel(()).0,
            waiting: Arc::default(),
            limiter: None,
        }
    }
}

impl Progress {
    pub fn limited(mib: u32) -> Self {
        Self {
            limiter: (mib > 0).then(|| {
                Arc::new(Limiter {
                    bytes_per_second: u64::from(mib) << 20,
                    next: Mutex::new(tokio::time::Instant::now()),
                })
            }),
            ..Self::default()
        }
    }

    // All workers, including the Java stage, share one bandwidth budget.
    pub(super) async fn throttle(&self, bytes: usize) {
        self.wait_until_running().await;
        if let Some(limiter) = &self.limiter {
            let deadline = {
                let mut next = limiter.next.lock().unwrap();
                *next = (*next).max(tokio::time::Instant::now())
                    + Duration::from_secs_f64(bytes as f64 / limiter.bytes_per_second as f64);
                *next
            };
            self.gated(tokio::time::sleep_until(deadline)).await;
        }
    }

    pub fn retrying(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) != 0
    }

    pub fn retry_now(&self) {
        self.retry.send_replace(());
    }

    pub(super) async fn backoff(&self, delay: Duration) {
        let mut signal = self.retry.subscribe();
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _waiting = Waiting(&self.waiting);
        tokio::select! {
            _ = signal.changed() => (),
            _ = tokio::time::sleep(delay) => (),
        }
        self.wait_until_running().await;
    }

    #[cfg(test)]
    pub(crate) fn preview(
        received: u64,
        bytes: u64,
        finished: usize,
        files: usize,
        rate: u64,
    ) -> Self {
        let progress = Self::default();
        progress.set(Stage::Downloading {
            received,
            bytes,
            finished,
            files,
        });
        let now = Instant::now();
        progress.state.lock().unwrap().samples = VecDeque::from([
            (
                now - Duration::from_secs(2),
                received.saturating_sub(2 * rate),
            ),
            (now, received),
        ]);
        progress
    }

    pub fn snapshot(&self) -> Stage {
        self.state.lock().unwrap().stage
    }

    pub fn single_file(bytes: u64) -> Self {
        let progress = Self::default();
        progress.set(Stage::Downloading {
            received: 0,
            bytes,
            finished: 0,
            files: 1,
        });
        progress
    }

    pub fn transfer(&self) -> Option<Transfer> {
        let state = self.state.lock().unwrap();
        let Stage::Downloading {
            received,
            bytes,
            files,
            finished,
        } = state.stage
        else {
            return None;
        };
        let paused = *self.paused.borrow();
        let speed = if paused {
            None
        } else {
            state.speed(Instant::now())
        };
        Some(Transfer {
            received,
            bytes,
            files,
            finished,
            paused,
            speed,
        })
    }

    pub fn pause(&self, pause: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        let Stage::Downloading {
            received, bytes, ..
        } = state.stage
        else {
            return false;
        };
        // A pending write may finish during a pause, even the very last write.
        if (pause && received >= bytes) || *self.paused.borrow() == pause {
            return false;
        }
        state.reset_speed(Instant::now());
        self.paused.send_replace(pause);
        true
    }

    pub async fn wait_until_running(&self) {
        if *self.paused.borrow() {
            let mut receiver = self.paused.subscribe();
            let _ = receiver.wait_for(|paused| !*paused).await;
        }
    }

    // Let an outstanding read finish, then hold its result until resume.
    // Dropping the outer task also drops the in-flight response and temp file.
    pub async fn gated<T>(&self, io: impl Future<Output = T>) -> T {
        self.wait_until_running().await;
        let result = io.await;
        self.wait_until_running().await;
        result
    }

    pub fn validating_java(&self) {
        self.set(Stage::ValidatingJava);
    }

    // At the Java/game boundary, either accept the pause or enter the probe.
    // Taking the snapshot and switching stages together avoids losing a click.
    pub(super) async fn begin_java_probe(&self) -> Stage {
        loop {
            self.wait_until_running().await;
            let mut state = self.state.lock().unwrap();
            if !*self.paused.borrow() {
                return std::mem::replace(&mut state.stage, Stage::ValidatingJava);
            }
        }
    }

    pub(super) fn set(&self, stage: Stage) {
        let mut state = self.state.lock().unwrap();
        state.stage = stage;
        state.reset_speed(Instant::now());
        self.paused.send_replace(false);
    }

    pub(super) fn checked(&self) {
        if let Stage::Checking { checked, .. } = &mut self.state.lock().unwrap().stage {
            *checked += 1;
        }
    }

    pub(crate) fn attempt(&self) -> Attempt<'_> {
        Attempt {
            progress: self,
            partial: 0,
        }
    }
}

// Bytes from unfinished temporary files must not count twice on retry.
pub(crate) struct Attempt<'a> {
    progress: &'a Progress,
    partial: u64,
}

impl Attempt<'_> {
    pub(super) fn reused(&mut self, size: u64) {
        self.partial += size;
        let mut state = self.progress.state.lock().unwrap();
        if let Stage::Downloading { received, .. } = &mut state.stage {
            *received += size;
            state.reset_speed(Instant::now());
        }
    }

    pub(crate) fn record(&mut self, size: u64) {
        self.partial += size;
        self.progress
            .state
            .lock()
            .unwrap()
            .record(size, Instant::now());
    }

    pub(crate) fn finish(mut self) {
        self.partial = 0;
        if let Stage::Downloading { finished, .. } = &mut self.progress.state.lock().unwrap().stage
        {
            *finished += 1;
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let mut state = self.progress.state.lock().unwrap();
        if self.partial > 0
            && let Stage::Downloading { received, .. } = &mut state.stage
        {
            *received -= self.partial;
            state.reset_speed(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_transfers_share_one_limit() {
        let progress = Progress::limited(1);
        let second = progress.clone();
        let start = tokio::time::Instant::now();
        tokio::join!(progress.throttle(65536), second.throttle(65536));
        assert!(start.elapsed() >= Duration::from_millis(120));
    }

    #[tokio::test]
    async fn retry_now_wakes_workers_without_overriding_pause() {
        let progress = Progress::single_file(10);
        let wait = || progress.backoff(Duration::from_secs(30));
        let mut job = Box::pin(async { tokio::join!(wait(), wait()) });
        let pending = Duration::from_millis(15);
        assert!(tokio::time::timeout(pending, &mut job).await.is_err());
        assert!(progress.retrying());
        assert!(progress.pause(true));
        progress.retry_now();
        assert!(tokio::time::timeout(pending, &mut job).await.is_err());
        assert!(progress.pause(false));
        tokio::time::timeout(Duration::from_secs(2), job)
            .await
            .unwrap();
        assert!(!progress.retrying());
    }

    #[test]
    fn rolling_speed_excludes_stalls_and_resets_after_retries_or_resuming() {
        let progress = Progress::single_file(1200);
        {
            let mut state = progress.state.lock().unwrap();
            let start = Instant::now();
            state.reset_speed(start);
            state.record(100, start + Duration::from_millis(200));
            assert_eq!(state.speed(start + Duration::from_millis(200)), None);
            state.record(300, start + Duration::from_secs(1));
            assert_eq!(state.speed(start + Duration::from_secs(1)), Some(400));
            assert_eq!(state.speed(start + Duration::from_secs(5)), None);
            state.record(50, start + Duration::from_secs(7));
            assert_eq!(state.speed(start + Duration::from_secs(7)), None);
            state.record(100, start + Duration::from_secs(8));
            assert_eq!(state.speed(start + Duration::from_secs(8)), Some(100));
        }
        let info = progress.transfer().unwrap();
        assert_eq!(
            Transfer {
                speed: Some(100),
                ..info
            }
            .eta(),
            Some(7)
        );
        assert_eq!(
            Transfer {
                speed: Some(0),
                ..info
            }
            .eta(),
            None
        );
        assert!(progress.pause(true));
        assert_eq!(progress.transfer().unwrap().eta(), None);
        assert!(progress.pause(false));
        assert_eq!(progress.transfer().unwrap().speed, None);
        {
            let mut retry = progress.attempt();
            retry.record(500);
        }
        let info = progress.transfer().unwrap();
        assert_eq!(info.received, 550);
        assert_eq!(info.speed, None);
    }

    #[tokio::test]
    async fn pause_blocks_all_workers_and_resume_wakes_them_even_at_the_last_byte() {
        let progress = Progress::single_file(100);
        assert!(progress.pause(true));
        assert!(!progress.pause(true));
        let started = std::cell::Cell::new(0);
        let worker = || progress.gated(async { started.set(started.get() + 1) });
        let mut group = Box::pin(async { tokio::join!(worker(), worker()) });
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut group)
                .await
                .is_err()
        );
        assert_eq!(started.get(), 0);
        let mut writing = progress.attempt();
        writing.record(100);
        assert!(progress.pause(false));
        tokio::time::timeout(Duration::from_secs(2), group)
            .await
            .unwrap();
        assert_eq!(started.get(), 2);
        assert!(!progress.pause(true));
        assert!(progress.transfer().unwrap().fraction() < 1.);
        writing.finish();
        assert_eq!(progress.transfer().unwrap().fraction(), 1.);
    }
}
