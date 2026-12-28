//! The connections of web sockets, without anything of a script.
//!
//! One thread serves all of them, those that a program opens and those that come to its server. A script never waits for
//! it. What it sends goes into a queue, and what came lies in a [`Mailbox`] until the script gets it at the start of a tick.
//!
//! Both queues have an end. If the other side reads too slowly, what waits for it grows until the connection is ended. If
//! the script takes nothing, as at a breakpoint, the thread stops reading. Then the other side can't send any more, and
//! nothing is thrown away.
//!
//! In a browser the web sockets of the page do that work. What goes for both is here, and the two ways are in `links`.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
#[path = "links/native.rs"]
mod way;
#[cfg(target_arch = "wasm32")]
#[path = "links/page.rs"]
mod way;
pub use way::*;

/// What a message takes up beside its text, so that many empty ones have an end too.
const EXTRA: usize = 64;

/// How much there may be of everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// Bytes of one message.
    pub message: usize,
    /// Bytes that wait at one connection, for each direction.
    pub each: usize,
    /// Bytes that wait at all connections together, for each direction.
    pub all: usize,
}

impl Default for Caps {
    fn default() -> Self {
        Self { message: 1 << 20, each: 4 << 20, all: 64 << 20 }
    }
}

/// What one side sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Text(Text),
    Bytes(bytes::Bytes),
}

impl Data {
    pub fn len(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Bytes(bytes) => bytes.len(),
        }
    }
}

/// Which way a connection ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// One side said goodbye.
    Closed,
    /// It broke, or nobody answered any more.
    Lost,
    /// One side broke a rule, for example with a message that is too long.
    Failed,
}

/// Why a connection is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub how: How,
    /// The number of the protocol, if somebody said one.
    pub code: Option<u16>,
    pub reason: String,
}

impl End {
    pub fn lost(reason: impl Into<String>) -> Self {
        Self { how: How::Lost, code: None, reason: reason.into() }
    }
    pub fn failed(code: u16, reason: impl Into<String>) -> Self {
        Self { how: How::Failed, code: Some(code), reason: reason.into() }
    }
    pub fn closed(code: u16, reason: impl Into<String>) -> Self {
        Self { how: How::Closed, code: Some(code), reason: reason.into() }
    }

    /// What the goodbye of the other side says, if it says anything.
    fn said(goodbye: Option<(u16, String)>) -> Self {
        let Some((code, reason)) = goodbye else {
            return Self { how: How::Closed, code: None, reason: String::new() };
        };
        // With these somebody complains, 1002 of the protocol and 1009 of a message that is too long.
        let how = match code {
            1002 | 1003 | 1007..=1011 => How::Failed,
            _ => How::Closed,
        };
        Self { how, code: Some(code), reason }
    }
}

/// `4 MB` for a limit in bytes.
pub(crate) fn size(bytes: usize) -> String {
    match bytes {
        n if n >= 1 << 20 && n % (1 << 20) == 0 => format!("{} MB", n >> 20),
        n if n >= 1 << 10 && n % (1 << 10) == 0 => format!("{} KB", n >> 10),
        n => format!("{n} bytes"),
    }
}

/// What the thread of the network tells of a connection.
pub enum News {
    /// It is there. A program waits for this one behind `ws.connect`.
    Open,
    /// It never came about, and why.
    Refused(String),
    /// With what it takes up as long as it waits.
    Message(Data, Option<Load>),
    End(End),
    /// Somebody wants something from the server with this number.
    #[cfg(feature = "server")]
    Asked(Box<crate::server::Asked>),
}

impl News {
    /// The same once more, for a tick that is played again. A server has none of that.
    pub fn again(&self) -> Option<Self> {
        Some(match self {
            Self::Open => Self::Open,
            Self::Refused(why) => Self::Refused(why.clone()),
            Self::Message(data, _) => Self::Message(data.clone(), None),
            Self::End(end) => Self::End(end.clone()),
            #[cfg(feature = "server")]
            Self::Asked(_) => return None,
        })
    }
}

impl std::fmt::Debug for Mailbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mailbox({} messages)", self.letters().len())
    }
}

/// How many bytes wait, at one connection and at all of them.
#[derive(Debug, Default)]
struct Scale {
    all: AtomicUsize,
    /// Rings when something is taken off.
    #[cfg(not(target_arch = "wasm32"))]
    lighter: tokio::sync::Notify,
}

/// What a message that waits takes up. It counts until this is dropped.
#[derive(Debug)]
pub struct Load {
    bytes: usize,
    own: Arc<AtomicUsize>,
    scale: Arc<Scale>,
}

impl Load {
    fn new(bytes: usize, own: &Arc<AtomicUsize>, scale: &Arc<Scale>) -> Self {
        let bytes = bytes + EXTRA;
        own.fetch_add(bytes, Ordering::Relaxed);
        scale.all.fetch_add(bytes, Ordering::Relaxed);
        Self { bytes, own: own.clone(), scale: scale.clone() }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.own.fetch_sub(self.bytes, Ordering::Relaxed);
        self.scale.all.fetch_sub(self.bytes, Ordering::Relaxed);
        #[cfg(not(target_arch = "wasm32"))]
        self.scale.lighter.notify_waiters();
    }
}

/// What came for the scripts of one thread, in its order.
#[derive(Default)]
pub struct Mailbox {
    letters: Mutex<VecDeque<(i64, News)>>,
    bell: Condvar,
    arrived: Arc<Scale>,
}

impl Mailbox {
    fn letters(&self) -> MutexGuard<'_, VecDeque<(i64, News)>> {
        self.letters.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub(crate) fn put(&self, id: i64, news: News) {
        self.letters().push_back((id, news));
        self.bell.notify_all();
    }
    /// All that has come up to now.
    pub fn take(&self) -> VecDeque<(i64, News)> {
        std::mem::take(&mut *self.letters())
    }
    pub fn has_some(&self) -> bool {
        !self.letters().is_empty()
    }
    /// Waits until there is something, but no longer than this. Whether there is.
    pub fn wait(&self, at_most: Duration) -> bool {
        let letters = self.letters();
        let (letters, _) = self
            .bell
            .wait_timeout_while(letters, at_most, |letters| letters.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        !letters.is_empty()
    }
}

/// Where the connections of one thread of scripts report to, and what waits at all of them.
#[derive(Clone, Debug, Default)]
pub struct Office {
    pub mailbox: Arc<Mailbox>,
    leaving: Arc<Scale>,
    /// Connections that still have something to do, for [`Self::settle`].
    busy: Arc<(Mutex<usize>, Condvar)>,
}

impl Office {
    /// How many bytes wait for all other sides together.
    pub fn waiting(&self) -> usize {
        self.leaving.all.load(Ordering::Relaxed)
    }
    /// Gives the connections the time to send what waits and to say goodbye, for a program that ends. Their links have to
    /// be gone.
    pub fn settle(&self, at_most: Duration) {
        let count = self.busy.0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.busy.1.wait_timeout_while(count, at_most, |busy| *busy > 0));
    }
}

/// The reason of a goodbye has no more than 123 bytes.
pub(crate) fn short(reason: &str) -> &str {
    let mut end = reason.len().min(123);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_cut_between_two_letters() {
        let long = "ä".repeat(100);
        assert_eq!(short(&long).len(), 122);
        assert_eq!(short("bye"), "bye");
        assert_eq!([size(4 << 20), size(1536), size(2048)], ["4 MB", "1536 bytes", "2 KB"]);
    }
}
