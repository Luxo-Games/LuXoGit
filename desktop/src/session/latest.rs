//! One active read and one replaceable request per tab and kind of data.
//! The worker drains the slot outside the lock and exits as soon as it is
//! empty. Neither replacement nor closing a tab waits for Git.
use super::{Context, Job};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Default)]
pub(crate) struct Latest(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    running: bool,
    next: Option<Box<dyn FnOnce() + Send>>,
}

pub(super) struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl<T> Job<T> {
    pub(crate) fn cancel_read(&self) {
        if let Some(flag) = &self.cancel {
            flag.0.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.0.load(Ordering::Relaxed))
    }
}

impl Latest {
    pub(crate) fn submit<T: Send + 'static>(
        &self,
        ctx: &Context,
        read: impl FnOnce(&AtomicBool) -> io::Result<T> + Send + 'static,
    ) -> Job<T> {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let flag = Arc::new(AtomicBool::new(false));
        let cancel = Some(Cancel(flag.clone()));
        let mut queue = self.0.lock().unwrap();
        queue.next = Some(Box::new(move || {
            if flag.load(Ordering::Relaxed) {
                return;
            }
            // A failed reader must not strand the next request.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&flag)))
                .unwrap_or_else(|_| Err(io::Error::other("Reader stopped.")));
            if !flag.load(Ordering::Relaxed) && sender.send(result).is_ok() {
                ctx.request_repaint();
            }
        }));
        if !queue.running {
            queue.running = true;
            let worker = self.clone();
            thread::spawn(move || worker.drain());
        }
        Job { receiver, cancel }
    }

    fn drain(&self) {
        loop {
            let mut queue = self.0.lock().unwrap();
            let Some(read) = queue.next.take() else {
                queue.running = false;
                return;
            };
            drop(queue);
            read();
        }
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        !self.0.lock().unwrap().running
    }
}
