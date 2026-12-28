//! The connections of a program and of a game that is no page in a browser. One thread serves all of them.
use super::*;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use std::sync::OnceLock;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tungstenite::protocol::frame::{CloseFrame, coding::CloseCode};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{AUTHORIZATION, HeaderName, HeaderValue};
use tungstenite::http::{Request, Uri};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Bytes, Error as Broken, Message, Utf8Bytes};

pub(crate) type Text = Utf8Bytes;

/// How often the other side is asked whether it is still there.
const BEAT: Duration = Duration::from_secs(20);
/// After so long without any sign of it the connection is lost.
const SILENCE: Duration = Duration::from_secs(40);
/// How long the other side has to answer a goodbye.
const GOODBYE: Duration = Duration::from_secs(2);
/// How long somebody has to answer whom a program calls.
const PATIENCE: Duration = Duration::from_secs(30);

impl End {
    fn of(broken: Broken, caps: &Caps) -> Self {
        match broken {
            Broken::ConnectionClosed | Broken::AlreadyClosed => said(None),
            Broken::Capacity(_) => {
                Self::failed(1009, format!("A message is longer than {}", size(caps.message)))
            }
            Broken::Utf8(_) => Self::failed(1007, "A text isn't UTF-8"),
            Broken::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake) => {
                Self::lost("The connection broke")
            }
            Broken::Protocol(what) => Self::failed(1002, format!("The other side doesn't keep to the protocol: {what}")),
            Broken::Io(why) => Self::lost(format!("The connection broke: {why}")),
            other => Self::lost(format!("The connection broke: {other}")),
        }
    }
}

enum Order {
    Send(Data, Load),
    Goodbye { code: u16, reason: String },
}

/// The script's end of a connection. If it is dropped, the other side is told goodbye.
#[derive(Debug)]
pub struct Link {
    orders: UnboundedSender<Order>,
    /// Cuts the connection off without a goodbye that would have to wait.
    cut: Arc<Notify>,
    waits: Arc<AtomicUsize>,
    leaving: Arc<Scale>,
}

impl std::fmt::Debug for Order {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Send(data, _) => write!(f, "Send({} bytes)", data.len()),
            Self::Goodbye { code, .. } => write!(f, "Goodbye({code})"),
        }
    }
}

impl Link {
    /// Puts a message into the queue. How much waits there is in [`Self::waiting`].
    pub fn send(&self, data: Data) {
        let load = Load::new(data.len(), &self.waits, &self.leaving);
        // The connection may be over, and the news of it on its way.
        let _ = self.orders.send(Order::Send(data, load));
    }
    /// Sends what still waits, says goodbye and doesn't wait for the answer.
    pub fn goodbye(&self, code: u16, reason: impl Into<String>) {
        let _ = self.orders.send(Order::Goodbye { code, reason: reason.into() });
    }
    /// Ends it at once. What waits is lost.
    pub fn cut(&self) {
        self.cut.notify_one();
    }
    /// How many bytes wait for the other side.
    pub fn waiting(&self) -> usize {
        self.waits.load(Ordering::Relaxed)
    }
}

/// Counts a connection for as long as it is there.
pub(crate) struct Busy(Arc<(Mutex<usize>, Condvar)>);

impl Busy {
    fn new(count: &Arc<(Mutex<usize>, Condvar)>) -> Self {
        *count.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self(count.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.1.notify_all();
    }
}

/// The far end of a [`Link`], for the thread that serves it.
pub(crate) struct Far {
    id: i64,
    orders: UnboundedReceiver<Order>,
    cut: Arc<Notify>,
    mailbox: Arc<Mailbox>,
    caps: Caps,
    _busy: Busy,
}

impl Office {
    /// Both ends of a connection that is about to come.
    pub(crate) fn link(&self, id: i64, caps: Caps) -> (Link, Far) {
        let (orders, taken) = unbounded_channel();
        let cut = Arc::<Notify>::default();
        let link = Link { orders, cut: cut.clone(), waits: Arc::default(), leaving: self.leaving.clone() };
        let far = Far { id, orders: taken, cut, mailbox: self.mailbox.clone(), caps, _busy: Busy::new(&self.busy) };
        (link, far)
    }
    #[cfg(feature = "server")]
    pub(crate) fn busy(&self) -> Busy {
        Busy::new(&self.busy)
    }
    /// Calls a server. The mailbox gets how that went.
    pub(crate) fn call(&self, id: i64, caps: Caps, to: Address) -> Result<Link, String> {
        let network = network().map_err(|why| why.to_string())?;
        let (link, far) = self.link(id, caps);
        network.spawn(dial(far, to));
        Ok(link)
    }
}

/// What the goodbye of the other side says.
fn said(frame: Option<CloseFrame>) -> End {
    End::said(frame.map(|frame| (frame.code.into(), frame.reason.as_str().to_owned())))
}

/// The thread of the network. It begins with the first connection and ends with the program.
pub(crate) fn network() -> std::io::Result<Handle> {
    static NETWORK: OnceLock<Handle> = OnceLock::new();
    if let Some(handle) = NETWORK.get() {
        return Ok(handle.clone());
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build()?;
    let handle = runtime.handle().clone();
    // Two threads may come here at the same time. Then one runtime goes again.
    if NETWORK.set(handle).is_ok() {
        std::thread::Builder::new()
            .name("hidl network".into())
            .spawn(move || runtime.block_on(std::future::pending::<()>()))?;
    }
    NETWORK.get().cloned().ok_or_else(|| std::io::Error::other("the thread of the network doesn't start"))
}

pub(crate) fn config(caps: &Caps) -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(caps.message)).max_frame_size(Some(caps.message))
}

impl Far {
    pub(crate) fn tell(&self, news: News) {
        self.mailbox.put(self.id, news);
    }

    /// Serves a connection whose greeting is done, until it is over.
    pub(crate) async fn serve<S>(mut self, socket: WebSocketStream<S>)
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let (mut out, mut inside) = socket.split();
        self.tell(News::Open);
        let own = Arc::<AtomicUsize>::default();
        let listening = listen(self.id, &mut inside, &self.mailbox, &own, &self.caps);
        let speaking = speak(&mut out, &mut self.orders);
        // Until when the other side has time to hear what was said last.
        let mut until = None;
        let end = tokio::select! {
            end = listening => {
                // The library has put its answer to a goodbye, or a complaint, in front of what is sent next.
                let complaint = complaint(&end);
                until = complaint.is_some().then(|| Instant::now() + GOODBYE);
                let _ = timeout(GOODBYE, async {
                    match complaint {
                        Some(frame) => _ = out.send(Message::Close(Some(frame))).await,
                        None => _ = out.flush().await,
                    }
                })
                .await;
                Some(end)
            }
            said = speaking => match said {
                // The script knows that it has said goodbye.
                Ok(()) => {
                    let latest = Instant::now() + GOODBYE;
                    until = Some(latest);
                    let _ = timeout_at(latest, async { while let Some(Ok(_)) = inside.next().await {} }).await;
                    None
                }
                Err(broken) => Some(End::of(broken, &self.caps)),
            },
            () = self.cut.notified() => None,
        };
        if let Some(end) = end {
            self.tell(News::End(end));
        }
        if let (Some(until), Ok(mut socket)) = (until, out.reunite(inside)) {
            let _ = timeout_at(until, drain(socket.get_mut())).await;
        }
    }
}

/// Takes what the other side still sends until it is through. A connection that is let go of while something lies unread in it
/// is broken off, and then the other side never reads what was said last.
async fn drain(socket: &mut (impl AsyncRead + AsyncWrite + Unpin)) {
    let _ = socket.shutdown().await;
    let mut waste = vec![0; 1 << 14];
    while socket.read(&mut waste).await.is_ok_and(|count| count > 0) {}
}

/// What the other side is told if it broke a rule.
fn complaint(end: &End) -> Option<CloseFrame> {
    let code = end.code.filter(|_| end.how == How::Failed)?;
    Some(CloseFrame { code: CloseCode::from(code), reason: short(&end.reason).into() })
}

/// Reads until the connection is over, and says why it is.
async fn listen(
    id: i64,
    inside: &mut (impl Stream<Item = Result<Message, Broken>> + Unpin),
    mailbox: &Mailbox,
    own: &Arc<AtomicUsize>,
    caps: &Caps,
) -> End {
    let mut heard = Instant::now();
    loop {
        if room(own, &mailbox.arrived, caps).await {
            // Nobody has read what the other side answered in the meantime.
            heard = Instant::now();
        }
        let data = match timeout_at(heard + SILENCE, inside.next()).await {
            Err(_) => return End::lost(format!("Nobody answered for {} seconds", SILENCE.as_secs())),
            Ok(None) => return End::lost("The connection broke"),
            Ok(Some(Err(broken))) => return End::of(broken, caps),
            Ok(Some(Ok(Message::Close(frame)))) => return said(frame),
            Ok(Some(Ok(Message::Text(text)))) => Some(Data::Text(text)),
            Ok(Some(Ok(Message::Binary(bytes)))) => Some(Data::Bytes(bytes)),
            // The library answers a ping itself.
            Ok(Some(Ok(_))) => None,
        };
        heard = Instant::now();
        if let Some(data) = data {
            let load = Load::new(data.len(), own, &mailbox.arrived);
            mailbox.put(id, News::Message(data, Some(load)));
        }
    }
}

/// Waits until the script has taken enough that there is room for more. Whether it had to wait.
async fn room(own: &AtomicUsize, scale: &Scale, caps: &Caps) -> bool {
    let is_full = || own.load(Ordering::Relaxed) >= caps.each || scale.all.load(Ordering::Relaxed) >= caps.all;
    let mut waited = false;
    loop {
        // Asked for before the look, so that nothing is taken off between the two unnoticed.
        let lighter = scale.lighter.notified();
        if !is_full() {
            return waited;
        }
        waited = true;
        lighter.await;
    }
}

/// Sends what the script gives and asks now and then whether the other side is there, until the script says goodbye or lets
/// go of the connection.
async fn speak(out: &mut (impl Sink<Message, Error = Broken> + Unpin), orders: &mut UnboundedReceiver<Order>) -> Result<(), Broken> {
    let mut beat = interval_at(Instant::now() + BEAT, BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let mut order = tokio::select! {
            order = orders.recv() => order,
            _ = beat.tick() => {
                out.send(Message::Ping(Bytes::new())).await?;
                continue;
            }
        };
        // All that waits goes out with one write.
        loop {
            match order {
                Some(Order::Send(data, load)) => {
                    out.feed(match data {
                        Data::Text(text) => Message::Text(text),
                        Data::Bytes(bytes) => Message::Binary(bytes),
                    })
                    .await?;
                    drop(load);
                }
                goodbye => {
                    let (code, reason) = match goodbye {
                        Some(Order::Goodbye { code, reason }) => (code, reason),
                        // Nobody holds the connection any more.
                        _ => (1000, String::new()),
                    };
                    let frame = CloseFrame { code: CloseCode::from(code), reason: short(&reason).into() };
                    out.send(Message::Close(Some(frame))).await?;
                    return Ok(());
                }
            }
            order = match orders.try_recv() {
                Ok(next) => Some(next),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => None,
            };
        }
        out.flush().await?;
    }
}

// ---- the way to a server --------------------------------------------------------------------------------------------------

/// Where a program wants to connect to.
#[derive(Debug)]
pub struct Address {
    request: Request<()>,
    host: String,
    port: u16,
    is_secure: bool,
    /// How the address is shown. A name and a password and what stands behind the `?` aren't in it, as the keys to servers
    /// often stand there.
    pub shown: String,
}

impl Address {
    pub fn read(url: &str, headers: Vec<(String, String)>) -> Result<Self, String> {
        let uri: Uri = url.trim().parse().map_err(|_| "this is no address".to_owned())?;
        let is_secure = match uri.scheme_str() {
            Some("ws") => false,
            Some("wss") => true,
            _ => return Err("the address begins with `ws://` or `wss://`".into()),
        };
        let authority = uri.authority().ok_or("the address has no host")?.as_str();
        let (login, place) = match authority.rsplit_once('@') {
            Some((login, place)) => (Some(login), place),
            None => (None, authority),
        };
        let host = uri.host().filter(|host| !host.is_empty()).ok_or("the address has no host")?;
        let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        let port = uri.port_u16().unwrap_or(if is_secure { 443 } else { 80 });
        let scheme = uri.scheme_str().unwrap_or("ws");
        let shown = format!("{scheme}://{place}{}", uri.path());
        let path = uri.path_and_query().map_or("/", |path| path.as_str());
        let plain = format!("{scheme}://{place}{path}");
        let mut request = plain.into_client_request().map_err(|_| "this is no address".to_owned())?;
        if let Some(login) = login {
            use base64::Engine;
            let login = percent_decoded(login);
            let login = base64::engine::general_purpose::STANDARD.encode(login);
            let login = HeaderValue::from_str(&format!("Basic {login}")).map_err(|_| "this is no address".to_owned())?;
            request.headers_mut().insert(AUTHORIZATION, login);
        }
        for (name, value) in headers {
            let wrong = || format!("a header can't be called '{}' or have this value", name.escape_debug());
            let known = HeaderName::from_bytes(name.as_bytes()).map_err(|_| wrong())?;
            // What makes a web socket of the connection is no business of the script.
            if ["connection", "upgrade", "sec-websocket-key", "sec-websocket-version", "sec-websocket-extensions"].contains(&known.as_str()) {
                return Err(format!("the header '{name}' belongs to the connection itself"));
            }
            request.headers_mut().insert(known, HeaderValue::from_str(&value).map_err(|_| wrong())?);
        }
        Ok(Self { request, host, port, is_secure, shown })
    }
}

/// `%40` in a name or a password is an `@`.
fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).and_then(|&byte| (byte as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match (byte, digit(at + 1), digit(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            _ => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

/// Who may be behind `wss://`. The certificates of the large authorities are in the program itself, so it needs nothing of the
/// computer.
fn trusted() -> Result<Arc<rustls::ClientConfig>, String> {
    static TRUSTED: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(known) = TRUSTED.get() {
        return Ok(known.clone());
    }
    let mut roots = rustls::RootCertStore::empty();
    roots.roots.extend_from_slice(webpki_roots::TLS_SERVER_ROOTS);
    // rustls marks the `ring` provider as deprecated because it has no post-quantum key exchange. The other provider,
    // `aws-lc`, needs CMake to build.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|why| why.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TRUSTED.get_or_init(|| Arc::new(config)).clone())
}

/// Calls a server and then serves the connection. Whoever waits for it is told in either case.
async fn dial(mut far: Far, to: Address) {
    let caps = far.caps;
    let place = format!("{}:{}", to.host, to.port);
    let reached = tokio::select! {
        reached = timeout(PATIENCE, reach(to, caps)) => {
            reached.unwrap_or_else(|_| Err(format!("{place} didn't answer for {} seconds", PATIENCE.as_secs())))
        }
        // The script doesn't want it any more. It has nothing to send before the connection is there.
        _ = far.orders.recv() => return,
    };
    match reached {
        Ok(Reached::Plain(socket)) => far.serve(socket).await,
        Ok(Reached::Secure(socket)) => far.serve(*socket).await,
        Err(why) => far.tell(News::Refused(why)),
    }
}

enum Reached {
    Plain(WebSocketStream<TcpStream>),
    Secure(Box<WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>>),
}

async fn reach(to: Address, caps: Caps) -> Result<Reached, String> {
    let Address { request, host, port, is_secure, .. } = to;
    let stream = TcpStream::connect((host.as_str(), port)).await;
    let stream = stream.map_err(|why| format!("nobody is there at {host}:{port}: {why}"))?;
    // Small messages go out at once and don't wait for others.
    let _ = stream.set_nodelay(true);
    if !is_secure {
        return greet(request, stream, caps, &host).await.map(Reached::Plain);
    }
    let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| format!("{host} is no name of a server"))?;
    let stream = tokio_rustls::TlsConnector::from(trusted()?).connect(name, stream).await;
    let stream = stream.map_err(|why| format!("the connection to {host} isn't secure: {why}"))?;
    greet(request, stream, caps, &host).await.map(|socket| Reached::Secure(Box::new(socket)))
}

async fn greet<S>(request: Request<()>, stream: S, caps: Caps, host: &str) -> Result<WebSocketStream<S>, String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match tokio_tungstenite::client_async_with_config(request, stream, Some(config(&caps))).await {
        Ok((socket, _)) => Ok(socket),
        Err(Broken::Http(answer)) => Err(format!("{host} answered with {} and opened no web socket", answer.status())),
        Err(why) => Err(format!("{host} opened no web socket: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_shows_no_keys() {
        let read = |url: &str| Address::read(url, vec![]);
        let address = read("wss://ann:se%40cret@example.com/live?key=abc").unwrap();
        assert_eq!((address.shown.as_str(), address.host.as_str(), address.port), ("wss://example.com/live", "example.com", 443));
        assert_eq!(address.request.uri(), "wss://example.com/live?key=abc");
        assert_eq!(address.request.headers()["host"], "example.com");
        // `ann:se@cret`
        assert_eq!(address.request.headers()["authorization"], "Basic YW5uOnNlQGNyZXQ=");
        let address = read("ws://[::1]:8080").unwrap();
        assert_eq!((address.shown.as_str(), address.host.as_str(), address.port), ("ws://[::1]:8080/", "::1", 8080));
        for wrong in ["http://example.com", "example.com", "ws://", "", "ws://a b"] {
            let why = read(wrong).unwrap_err();
            assert!(!why.contains("example"), "{wrong}: {why}");
        }
        let headers = |name: &str| Address::read("ws://a", vec![(name.into(), "x".into())]);
        assert!(headers("authorization").is_ok());
        assert!(headers("Upgrade").unwrap_err().contains("belongs to the connection"));
        assert!(headers("a b").is_err());
    }
}
