use std::io;

// Two async workers suffice for the GUI. Idle blocking workers expire separately.
pub struct Executor(tokio::runtime::Runtime);
impl iced::Executor for Executor {
    fn new() -> io::Result<Self> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_keep_alive(std::time::Duration::from_secs(2))
            .enable_all()
            .build()
            .map(Self)
    }
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        drop(self.0.spawn(task));
    }
    fn block_on<T>(&self, task: impl Future<Output = T>) -> T {
        self.0.block_on(task)
    }
    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _in = self.0.enter();
        f()
    }
}
