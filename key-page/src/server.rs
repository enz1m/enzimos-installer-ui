//! The web server: one page at one secret path, for one phone whose owner sees the code.

use crate::{Texts, mask, network::Network};
use rustix::net::{RecvFlags, recv};
use rustix::time::{ClockId, clock_gettime};
use std::io::{self, Read, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// What the process says once a phone sent the form.
pub(crate) const SENT: &str = "sent";

const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
const REQUEST_TIME: Duration = Duration::from_secs(5);
const REQUEST_HEAD: usize = 8 * 1024;
const FORM: usize = 4 * 1024;
/// Connections at the same time, and how many of them one device may have.
const CONNECTIONS: usize = 16;
const CONNECTIONS_EACH: usize = 4;
/// How often to look whether the computer slept or changed its network.
const LOOK: Duration = Duration::from_secs(2);
/// A look that comes this late means that the computer slept.
const ASLEEP: Duration = Duration::from_secs(5);
/// 26 letters out of 32 are 130 random bits.
const SECRET: usize = 26;
const CODE: usize = 6;
/// Wrong codes from all phones together before the page closes.
const TRIES: u8 = 5;

pub(crate) struct Server {
    listener: TcpListener,
    shared: Arc<Shared>,
}

struct Shared {
    network: Network,
    path: String,
    code: String,
    page: String,
    save: String,
    sent: String,
    door: Mutex<Door>,
    closed: AtomicBool,
    connections: Mutex<Vec<Ipv4Addr>>,
}

#[derive(Default)]
struct Door {
    wrong: u8,
    /// Where the form goes that the right code opened. A later right code replaces it.
    token: Option<String>,
}

impl Server {
    pub(crate) fn bind(network: Network, texts: &Texts, mask: &str) -> io::Result<Self> {
        let path = secret()?;
        Ok(Self {
            listener: TcpListener::bind((network.address, 0))?,
            shared: Arc::new(Shared {
                network,
                page: fill(include_str!("page.html"), texts, &path),
                save: fill(
                    &include_str!("save.html")
                        .replace("{letters}", &String::from_utf8_lossy(mask::LETTERS))
                        .replace("{mask}", mask),
                    texts,
                    &path,
                ),
                sent: fill(include_str!("sent.html"), texts, &path),
                path,
                code: digits()?,
                door: Mutex::default(),
                closed: AtomicBool::new(false),
                connections: Mutex::default(),
            }),
        })
    }

    pub(crate) fn address(&self) -> io::Result<String> {
        let address = self.listener.local_addr()?;
        Ok(format!("http://{address}/{}", self.shared.path))
    }

    pub(crate) fn code(&self) -> &str {
        &self.shared.code
    }

    /// Serves until the form was sent, the code was wrong too often, `owner` ends, the time is up
    /// or the computer slept or changed its network. Tells whether the form was sent.
    pub(crate) fn run(
        self,
        mut owner: impl Read + Send + 'static,
        same_network: impl Fn(&Network) -> bool,
    ) -> bool {
        let (end, ended) = mpsc::channel();
        let gone = end.clone();
        std::thread::spawn(move || {
            let _ = io::copy(&mut owner, &mut io::sink());
            let _ = gone.send(false);
        });
        let Self { listener, shared } = self;
        let network = shared.network.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let Some(peer) = shared.admit(&stream) else {
                    continue;
                };
                let (shared, end) = (Arc::clone(&shared), end.clone());
                std::thread::spawn(move || {
                    if let Ok(Some(sent)) = shared.answer(stream) {
                        let _ = end.send(sent);
                    }
                    shared.leave(peer);
                });
            }
        });
        let clock = || {
            let time = clock_gettime(ClockId::Boottime);
            Duration::new(
                time.tv_sec.unsigned_abs(),
                time.tv_nsec.try_into().unwrap_or(0),
            )
        };
        // This clock goes on while the computer sleeps, the wait below doesn't.
        let opened = clock();
        let mut looked = opened;
        loop {
            match ended.recv_timeout(LOOK) {
                Ok(sent) => return sent,
                Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let now = clock();
            if now - opened >= OPEN_FOR || now - looked >= LOOK + ASLEEP || !same_network(&network)
            {
                return false;
            }
            looked = now;
        }
    }
}

impl Shared {
    /// Lets in devices from the same network, but not programs on this computer.
    fn admit(&self, stream: &TcpStream) -> Option<Ipv4Addr> {
        let Ok(SocketAddr::V4(peer)) = stream.peer_addr() else {
            return None;
        };
        let peer = *peer.ip();
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let allowed = self.network.contains(peer)
            && peer != self.network.address
            && connections.len() < CONNECTIONS
            && connections.iter().filter(|other| **other == peer).count() < CONNECTIONS_EACH;
        allowed.then(|| {
            connections.push(peer);
            peer
        })
    }

    fn leave(&self, peer: Ipv4Addr) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(place) = connections.iter().position(|other| *other == peer) {
            connections.swap_remove(place);
        }
    }

    /// Answers one request. When it closes the page, tells whether that was the form.
    fn answer(&self, mut stream: TcpStream) -> io::Result<Option<bool>> {
        if self.closed.load(Ordering::Acquire) {
            return Ok(None);
        }
        let deadline = Instant::now() + REQUEST_TIME;
        stream.set_write_timeout(Some(REQUEST_TIME))?;
        let head = read_head(&mut stream, deadline)?;
        let mut words = head.lines().next().unwrap_or_default().split(' ');
        let (method, target) = (words.next(), words.next().unwrap_or_default());
        let (path, form) = match target.strip_prefix('/').unwrap_or_default().split_once('/') {
            Some((path, form)) => (path, Some(form)),
            None => (target.strip_prefix('/').unwrap_or_default(), None),
        };
        if !same(path, &self.path) {
            return respond(&mut stream, "404 Not Found", "").map(|()| None);
        }
        match (method, form) {
            (Some("GET"), None) => respond(&mut stream, "200 OK", &self.page).map(|()| None),
            (Some("POST"), Some("code")) => {
                let length = form_length(&head).ok_or(io::ErrorKind::InvalidData)?;
                let mut code = [0; CODE];
                if length == CODE {
                    stream.set_read_timeout(Some(left(deadline)?))?;
                    stream.read_exact(&mut code)?;
                } else {
                    discard(&stream, length, deadline)?;
                }
                self.enter(&mut stream, &code)
            }
            (Some("POST"), Some(token)) if self.opened(token) => {
                discard(
                    &stream,
                    form_length(&head).ok_or(io::ErrorKind::InvalidData)?,
                    deadline,
                )?;
                if self.closed.swap(true, Ordering::AcqRel) {
                    return Ok(None);
                }
                // The form is here, so the page is used up even if the answer gets lost.
                let _ = respond(&mut stream, "200 OK", &self.sent);
                Ok(Some(true))
            }
            _ => respond(&mut stream, "404 Not Found", "").map(|()| None),
        }
    }

    fn enter(&self, stream: &mut TcpStream, code: &[u8]) -> io::Result<Option<bool>> {
        let token = secret()?;
        let mut door = self.door.lock().unwrap_or_else(PoisonError::into_inner);
        // Codes that waited here together must not get more tries than one after the other.
        if self.closed.load(Ordering::Acquire) {
            return Ok(None);
        }
        if same_bytes(code, self.code.as_bytes()) {
            let form = self.save.replace("{token}", &token);
            door.token = Some(token);
            drop(door);
            return respond(stream, "200 OK", &form).map(|()| None);
        }
        door.wrong += 1;
        if door.wrong < TRIES {
            drop(door);
            return respond(stream, "403 Forbidden", "").map(|()| None);
        }
        self.closed.store(true, Ordering::Release);
        drop(door);
        let _ = respond(stream, "410 Gone", "");
        Ok(Some(false))
    }

    fn opened(&self, token: &str) -> bool {
        let door = self.door.lock().unwrap_or_else(PoisonError::into_inner);
        door.token.as_deref().is_some_and(|open| same(token, open))
    }
}

fn secret() -> io::Result<String> {
    let mut random = [0; SECRET];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    Ok(random
        .iter()
        .map(|byte| char::from(b"abcdefghijklmnopqrstuvwxyz234567"[usize::from(byte % 32)]))
        .collect())
}

fn digits() -> io::Result<String> {
    const CODES: u32 = 10_u32.pow(CODE as u32);
    let mut source = std::fs::File::open("/dev/urandom")?;
    loop {
        let mut random = [0; 4];
        source.read_exact(&mut random)?;
        let random = u32::from_ne_bytes(random);
        // Past the last whole multiple the low codes would be likelier.
        if random < u32::MAX - u32::MAX % CODES {
            return Ok(format!("{:06}", random % CODES));
        }
    }
}

/// Reads up to the empty line and not a byte further, so what the form holds is never seen.
fn read_head(stream: &mut TcpStream, deadline: Instant) -> io::Result<String> {
    let mut head = Vec::with_capacity(1024);
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() == REQUEST_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        stream.set_read_timeout(Some(left(deadline)?))?;
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn left(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

fn form_length(head: &str) -> Option<usize> {
    let (_, length) = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))?;
    length.trim().parse().ok().filter(|length| *length <= FORM)
}

/// Has the kernel drop the form. `TRUNC` on a TCP socket never copies the bytes to this process.
fn discard(stream: &TcpStream, mut length: usize, deadline: Instant) -> io::Result<()> {
    let mut untouched = [0u8; FORM];
    while length > 0 {
        stream.set_read_timeout(Some(left(deadline)?))?;
        let (_, dropped) = recv(stream, &mut untouched[..length], RecvFlags::TRUNC)?;
        if dropped == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        length = length.saturating_sub(dropped);
    }
    debug_assert!(untouched.iter().all(|byte| *byte == 0), "the form was read");
    Ok(())
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; \
         style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; \
         form-action 'self'; base-uri 'none'; frame-ancestors 'none'\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)
}

/// Compares without telling by the time it takes how much was right.
fn same(given: &str, secret: &str) -> bool {
    same_bytes(given.as_bytes(), secret.as_bytes())
}

fn same_bytes(given: &[u8], secret: &[u8]) -> bool {
    given.len() == secret.len()
        && given
            .iter()
            .zip(secret)
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}

fn fill(template: &str, texts: &Texts, path: &str) -> String {
    let mut page = template.replace("{path}", path);
    for (name, text) in texts.fields() {
        let text = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('{', "&#123;");
        page = page.replace(&format!("{{{name}}}"), &text);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_opens_with_the_code_and_ends_with_the_form() {
        let network = Network {
            // The test's own connections come from 127.0.0.1.
            address: Ipv4Addr::new(127, 0, 0, 2),
            mask: Ipv4Addr::new(255, 0, 0, 0),
            interface: String::new(),
            changes: String::new(),
        };
        let texts = Texts {
            name: "enzimOS \"<b>".to_owned(),
            ..Texts::default()
        };
        let server = Server::bind(network, &texts, "BCD").unwrap();
        let link = server.address().unwrap();
        let code = server.code().to_owned();
        let (address, path) = link["http://".len()..].split_once('/').unwrap();
        let ask = |request: String| {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        let (owner, keep) = std::os::unix::net::UnixStream::pair().unwrap();
        let running = std::thread::spawn(move || server.run(owner, |_| true));

        for wrong in ["", "done", "favicon.ico", &path[1..], &format!("{path}?")] {
            let answer = ask(format!("GET /{wrong} HTTP/1.1\r\n\r\n"));
            assert!(answer.starts_with("HTTP/1.1 404"));
            assert!(answer.ends_with("\r\n\r\n"));
        }
        let page = ask(format!("GET /{path} HTTP/1.1\r\n\r\n"));
        assert!(page.contains("id=\"c\"") && !page.contains("enzimOS") && !page.contains("BCD"));
        let post = |to: &str, body: &str| {
            let length = body.len();
            ask(format!(
                "POST /{path}/{to} HTTP/1.1\r\nContent-Length: {length}\r\n\r\n{body}"
            ))
        };
        assert!(post("code", "abcdef").starts_with("HTTP/1.1 403"));
        assert!(post("", "username=a").starts_with("HTTP/1.1 404"));
        let save = post("code", &code);
        assert!(save.contains("value=\"enzimOS &quot;&lt;b&gt;\""));
        assert!(save.contains("data-mask=\"BCD\""));
        // Without a name no browser sends the field.
        let key = save
            .split("<input id=\"p\"")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(key.contains("type=\"password\"") && !key.contains("name="));
        let form = save.split(&format!("action=\"/{path}/")).nth(1).unwrap();
        let token = form.split('"').next().unwrap();
        assert!(post(token, "username=a").starts_with("HTTP/1.1 200"));
        assert!(running.join().unwrap());
        drop(keep);
    }
}
