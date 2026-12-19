//! Bounded thread-safe MPMC channel built on `Mutex` and `Condvar`.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};

/// Errors returned by [`Sender`] and [`Receiver`] operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    /// Channel has been closed.
    Closed,
    /// Bounded channel is currently at capacity (`try_send`).
    Full,
    /// Channel is currently empty (`try_recv`).
    Empty,
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("channel closed"),
            Self::Full => f.write_str("channel is full"),
            Self::Empty => f.write_str("channel is empty"),
        }
    }
}

impl std::error::Error for ChannelError {}

#[derive(Debug)]
struct Inner<T> {
    queue: VecDeque<T>,
    capacity: usize,
    closed: bool,
}

#[derive(Debug)]
struct Shared<T> {
    inner: Mutex<Inner<T>>,
    not_empty: Condvar,
    not_full: Condvar,
}

/// Sending half of a bounded [`Channel`].
#[derive(Debug, Clone)]
pub struct Sender<T> {
    shared: Arc<Shared<T>>,
}

/// Receiving half of a bounded [`Channel`].
#[derive(Debug, Clone)]
pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
}

/// Creates a bounded channel with `capacity` (minimum `1`).
pub fn bounded<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    let cap = capacity.max(1);
    let shared = Arc::new(Shared {
        inner: Mutex::new(Inner {
            queue: VecDeque::with_capacity(cap.min(1_024)),
            capacity: cap,
            closed: false,
        }),
        not_empty: Condvar::new(),
        not_full: Condvar::new(),
    });
    (
        Sender {
            shared: Arc::clone(&shared),
        },
        Receiver { shared },
    )
}

impl<T> Sender<T> {
    /// Sends `value`, blocking if the channel is full until space opens or the channel closes.
    pub fn send(&self, value: T) -> Result<(), ChannelError> {
        let mut guard = self.shared.inner.lock().map_err(|_| ChannelError::Closed)?;
        while guard.queue.len() >= guard.capacity && !guard.closed {
            guard = self
                .shared
                .not_full
                .wait(guard)
                .map_err(|_| ChannelError::Closed)?;
        }
        if guard.closed {
            return Err(ChannelError::Closed);
        }
        guard.queue.push_back(value);
        self.shared.not_empty.notify_one();
        Ok(())
    }

    /// Attempts to send `value` without blocking.
    pub fn try_send(&self, value: T) -> Result<(), ChannelError> {
        let mut guard = self.shared.inner.lock().map_err(|_| ChannelError::Closed)?;
        if guard.closed {
            return Err(ChannelError::Closed);
        }
        if guard.queue.len() >= guard.capacity {
            return Err(ChannelError::Full);
        }
        guard.queue.push_back(value);
        self.shared.not_empty.notify_one();
        Ok(())
    }

    /// Closes the channel, waking all blocked senders and receivers.
    pub fn close(&self) {
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.closed = true;
            self.shared.not_empty.notify_all();
            self.shared.not_full.notify_all();
        }
    }
}

impl<T> Receiver<T> {
    /// Receives the next item, blocking until one arrives or the channel is closed and drained.
    pub fn recv(&self) -> Result<T, ChannelError> {
        let mut guard = self.shared.inner.lock().map_err(|_| ChannelError::Closed)?;
        while guard.queue.is_empty() && !guard.closed {
            guard = self
                .shared
                .not_empty
                .wait(guard)
                .map_err(|_| ChannelError::Closed)?;
        }
        let Some(item) = guard.queue.pop_front() else {
            return Err(ChannelError::Closed);
        };
        self.shared.not_full.notify_one();
        Ok(item)
    }

    /// Attempts to receive an item without blocking.
    pub fn try_recv(&self) -> Result<T, ChannelError> {
        let mut guard = self.shared.inner.lock().map_err(|_| ChannelError::Closed)?;
        if let Some(item) = guard.queue.pop_front() {
            self.shared.not_full.notify_one();
            return Ok(item);
        }
        if guard.closed {
            Err(ChannelError::Closed)
        } else {
            Err(ChannelError::Empty)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_channel_send_recv_and_close() {
        let (tx, rx) = bounded(2);
        tx.try_send(10).expect("send 1");
        tx.try_send(20).expect("send 2");
        assert_eq!(tx.try_send(30), Err(ChannelError::Full));

        assert_eq!(rx.recv(), Ok(10));
        assert_eq!(rx.try_recv(), Ok(20));
        assert_eq!(rx.try_recv(), Err(ChannelError::Empty));

        tx.close();
        assert_eq!(tx.send(40), Err(ChannelError::Closed));
        assert_eq!(rx.recv(), Err(ChannelError::Closed));
    }
}
