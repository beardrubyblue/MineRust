use std::sync::{Arc, Mutex};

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

// Publish a consistent snapshot to iced. No lock is held during I/O.
#[derive(Clone, Default)]
pub struct Progress(Arc<Mutex<Stage>>);

impl Progress {
    pub fn snapshot(&self) -> Stage {
        *self.0.lock().unwrap()
    }

    pub fn validating_java(&self) {
        self.set(Stage::ValidatingJava);
    }

    pub(super) fn set(&self, stage: Stage) {
        *self.0.lock().unwrap() = stage;
    }

    pub(super) fn checked(&self) {
        if let Stage::Checking { checked, .. } = &mut *self.0.lock().unwrap() {
            *checked += 1;
        }
    }

    pub(super) fn attempt(&self) -> Attempt<'_> {
        Attempt {
            progress: self,
            partial: 0,
        }
    }
}

// Bytes from unfinished temporary files must not count twice on retry.
pub(super) struct Attempt<'a> {
    progress: &'a Progress,
    partial: u64,
}

impl Attempt<'_> {
    pub(super) fn record(&mut self, size: u64) {
        self.partial += size;
        if let Stage::Downloading { received, .. } = &mut *self.progress.0.lock().unwrap() {
            *received += size;
        }
    }

    pub(super) fn finish(mut self) {
        self.partial = 0;
        if let Stage::Downloading { finished, .. } = &mut *self.progress.0.lock().unwrap() {
            *finished += 1;
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if self.partial > 0
            && let Stage::Downloading { received, .. } = &mut *self.progress.0.lock().unwrap()
        {
            *received -= self.partial;
        }
    }
}
