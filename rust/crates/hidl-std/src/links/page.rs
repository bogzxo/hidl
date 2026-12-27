//! The connections of a game that is a page in a browser. The web sockets of the page do the work.
//!
//! A page can do less than a program. It sends no headers, and nobody tells it why there was no connection. It can't ask whether
//! the other side is still there, nor make it wait. If the game takes nothing, what comes grows until the connection is ended.
use super::*;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

pub(crate) type Text = Arc<str>;

/// Where a game wants to connect to.
#[derive(Debug)]
pub struct Address {
    url: String,
    /// How the address is shown. What stands behind the `?` isn't in it, as the keys to servers often stand there.
    pub shown: String,
}

impl Address {
    pub fn read(url: &str, headers: Vec<(String, String)>) -> Result<Self, String> {
        let url = web_sys::Url::new(url.trim()).map_err(|_| "this is no address".to_owned())?;
        if !matches!(&*url.protocol(), "ws:" | "wss:") {
            return Err("the address begins with `ws://` or `wss://`".into());
        }
        if !headers.is_empty() {
            return Err("a game in a browser can't send `headers`".into());
        }
        if !url.username().is_empty() || !url.password().is_empty() {
            return Err("a game in a browser can't send a name and a password".into());
        }
        url.set_hash("");
        let shown = format!("{}//{}{}", url.protocol(), url.host(), url.pathname());
        Ok(Self { url: url.href(), shown })
    }
}

/// The script's end of a connection. If it is dropped, the other side is told goodbye.
pub struct Link {
    socket: WebSocket,
    /// The page calls these as long as they are set.
    _opened: Closure<dyn FnMut()>,
    _came: Closure<dyn FnMut(MessageEvent)>,
    _ended: Closure<dyn FnMut(CloseEvent)>,
}

impl Link {
    /// Puts a message into the queue of the page. How much waits there is in [`Self::waiting`].
    pub fn send(&self, data: Data) {
        // The connection may be over, and the news of it on its way.
        let _ = match data {
            Data::Text(text) => self.socket.send_with_str(&text),
            Data::Bytes(bytes) => self.socket.send_with_u8_array(&bytes),
        };
    }
    /// Sends what still waits, says goodbye and doesn't wait for the answer.
    pub fn goodbye(&self, code: u16, reason: impl Into<String>) {
        self.deaf();
        // A page may say no other number.
        let code = if matches!(code, 1000 | 3000..=4999) { code } else { 1000 };
        let _ = self.socket.close_with_code_and_reason(code, short(&reason.into()));
    }
    /// Ends it.
    pub fn cut(&self) {
        self.goodbye(1000, "");
    }
    /// How many bytes wait for the other side.
    pub fn waiting(&self) -> usize {
        self.socket.buffered_amount() as usize
    }
    /// Hears nothing any more.
    fn deaf(&self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.goodbye(1000, "");
    }
}

impl Office {
    /// Calls a server. The mailbox gets how that went.
    pub(crate) fn call(&self, id: i64, caps: Caps, to: Address) -> Result<Link, String> {
        let Address { url, shown } = to;
        let socket = WebSocket::new(&url).map_err(|_| "the browser doesn't allow this connection".to_owned())?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let is_there = Rc::new(Cell::new(false));
        let opened = Closure::<dyn FnMut()>::new({
            let (mailbox, is_there) = (self.mailbox.clone(), is_there.clone());
            move || {
                is_there.set(true);
                mailbox.put(id, News::Open);
            }
        });
        // Whoever ends it from here has said why, and hears of no other end.
        let is_over = Rc::new(Cell::new(false));
        let came = Closure::<dyn FnMut(MessageEvent)>::new({
            let (mailbox, socket, is_over) = (self.mailbox.clone(), socket.clone(), is_over.clone());
            let own = Arc::<AtomicUsize>::default();
            move |event: MessageEvent| {
                if is_over.get() {
                    return;
                }
                let data = event.data();
                let data = match data.as_string() {
                    Some(text) => Data::Text(text.into()),
                    None => Data::Bytes(js_sys::Uint8Array::new(&data).to_vec().into()),
                };
                let waits = own.load(Ordering::Relaxed);
                let end = if data.len() > caps.message {
                    End::failed(1009, format!("A message is longer than {}", size(caps.message)))
                } else if waits >= caps.each || mailbox.arrived.all.load(Ordering::Relaxed) >= caps.all {
                    End::failed(1008, format!("The game reads too slowly, {} waited for it", size(waits)))
                } else {
                    let load = Load::new(data.len(), &own, &mailbox.arrived);
                    return mailbox.put(id, News::Message(data, Some(load)));
                };
                is_over.set(true);
                let _ = socket.close();
                mailbox.put(id, News::End(end));
            }
        });
        let ended = Closure::<dyn FnMut(CloseEvent)>::new({
            let mailbox = self.mailbox.clone();
            move |event: CloseEvent| {
                if is_over.replace(true) {
                    return;
                }
                mailbox.put(id, match (is_there.get(), event.code()) {
                    (false, _) => News::Refused(format!("{shown} opened no web socket")),
                    // Nobody said goodbye.
                    (true, 1006) => News::End(End::lost("The connection broke")),
                    // It had no number.
                    (true, 1005) => News::End(End::said(None)),
                    (true, code) => News::End(End::said(Some((code, event.reason())))),
                });
            }
        });
        socket.set_onopen(Some(opened.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(came.as_ref().unchecked_ref()));
        socket.set_onclose(Some(ended.as_ref().unchecked_ref()));
        Ok(Link { socket, _opened: opened, _came: came, _ended: ended })
    }
}
