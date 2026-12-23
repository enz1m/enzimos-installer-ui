//! A one-time page on the local network that lets a phone save a recovery key.
//!
//! The page runs in a process of its own, which is never given the key. The QR code holds the key
//! under a random mask, in the part of its address that a browser keeps to itself. The process knows
//! only the mask and gives it to a phone whose owner enters the code from the computer's screen.
//! So neither the process nor what a phone remembers of the scan can tell the key.
//!
//! The phone offers to save the key when a form is sent, so there is a form, but its key field has
//! no name and browsers leave it out.
#![allow(
    clippy::missing_errors_doc,
    reason = "every error means the same: there is no page to show"
)]

mod mask;
mod network;
mod server;

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Mutex;

/// The first argument that makes a program call [`serve`] instead of starting normally.
pub const ARGUMENT: &str = "--recovery-key-page";

/// What the process says instead of an address.
const OPEN_WIFI: &str = "open Wi-Fi";

/// What the phone shows, in the person's language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Texts {
    /// Language tag of the other texts.
    pub lang: String,
    /// Asks for the code.
    pub enter_code: String,
    /// The button that sends the code.
    pub next: String,
    /// The code was wrong.
    pub wrong_code: String,
    /// The page was loaded again or is closed.
    pub scan_again: String,
    /// Heading after the right code.
    pub title: String,
    /// What to do there.
    pub intro: String,
    /// Label of the name field.
    pub name_label: String,
    /// The name the phone saves the key under. A phone keeps the old key without asking when it
    /// already has this name, so it must differ for every key.
    pub name: String,
    /// Label of the key field.
    pub key_label: String,
    /// The button that sends the form.
    pub button: String,
    /// What to do after the form was sent.
    pub sent: String,
}

impl Texts {
    fn fields(&self) -> [(&'static str, &str); 12] {
        [
            ("lang", &self.lang),
            ("enter_code", &self.enter_code),
            ("next", &self.next),
            ("wrong_code", &self.wrong_code),
            ("scan_again", &self.scan_again),
            ("title", &self.title),
            ("intro", &self.intro),
            ("name_label", &self.name_label),
            ("name", &self.name),
            ("key_label", &self.key_label),
            ("button", &self.button),
            ("sent", &self.sent),
        ]
    }

    fn write(&self, to: &mut impl io::Write) -> io::Result<()> {
        for (_, text) in self.fields() {
            writeln!(to, "{}", text.replace(char::is_control, " "))?;
        }
        to.flush()
    }

    fn read(from: &mut impl io::BufRead) -> io::Result<Self> {
        let mut next = || {
            let mut line = String::new();
            from.read_line(&mut line)?;
            Ok::<_, io::Error>(line.trim_end_matches('\n').to_owned())
        };
        Ok(Self {
            lang: next()?,
            enter_code: next()?,
            next: next()?,
            wrong_code: next()?,
            scan_again: next()?,
            title: next()?,
            intro: next()?,
            name_label: next()?,
            name: next()?,
            key_label: next()?,
            button: next()?,
            sent: next()?,
        })
    }
}

/// Why there is no page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// Anyone nearby can read and change what an open Wi-Fi carries.
    OpenWifi,
    /// No phone could reach this computer, or the page could not start.
    Unreachable,
}

impl From<io::Error> for Unavailable {
    fn from(_: io::Error) -> Self {
        Self::Unreachable
    }
}

/// A page that is being served. Dropping it closes the page.
#[derive(Debug)]
pub struct Page {
    link: String,
    code: String,
    child: Option<Child>,
    output: Mutex<Option<BufReader<ChildStdout>>>,
}

impl Page {
    /// Starts the page for `key` in a process of `program`, which calls [`serve`] when its first
    /// argument is [`ARGUMENT`]. Blocks for a moment.
    pub fn start(program: &Path, texts: &Texts, key: &str) -> Result<Self, Unavailable> {
        let (masked, mask) = mask::cover(key)?;
        let mut child = Command::new(program)
            .arg(ARGUMENT)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take().map(BufReader::new);
        let mut page = Self {
            link: String::new(),
            code: String::new(),
            child: Some(child),
            output: Mutex::new(None),
        };
        let mut output = output.ok_or(Unavailable::Unreachable)?;
        if let Some(input) = page.child.as_mut().and_then(|child| child.stdin.as_mut()) {
            writeln!(input, "{mask}")?;
            texts.write(input)?;
        }
        for line in [&mut page.link, &mut page.code] {
            output.read_line(line)?;
            line.truncate(line.trim_end().len());
        }
        if page.link == OPEN_WIFI {
            return Err(Unavailable::OpenWifi);
        }
        if page.code.is_empty() {
            return Err(Unavailable::Unreachable);
        }
        page.link.push('#');
        page.link.push_str(&masked);
        page.output = Mutex::new(Some(output));
        Ok(page)
    }

    /// A page that nobody serves, for pictures.
    #[must_use]
    pub fn example() -> Self {
        Self {
            link:
                "http://192.168.0.20:49152/abcdefghijklmnopqrstuvwxyz#ABCD-EFGH-JKMN-PQRS-TUWX-YZ34"
                    .to_owned(),
            code: "271828".to_owned(),
            child: None,
            output: Mutex::new(None),
        }
    }

    /// Six digits to enter on the phone. They are not in the QR code.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// What the QR code holds: the address and the masked key.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.link
    }

    /// A wait for the end of the page. It blocks and tells whether a phone sent the form.
    pub fn end(&self) -> impl FnOnce() -> bool + Send + 'static {
        let output = self.output.lock().ok().and_then(|mut output| output.take());
        move || {
            let mut line = String::new();
            output.is_some_and(|mut output| output.read_line(&mut line).is_ok())
                && line.trim_end() == server::SENT
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The page's own process: serves until a phone sent the form, the program that started it closes
/// the page or goes away, the code was wrong too often, the computer slept or changed its network,
/// or ten minutes have passed. Returns the exit code.
#[must_use]
pub fn serve() -> i32 {
    let run = || {
        rustix::thread::set_no_new_privs(true)?;
        let mut input = BufReader::new(io::stdin());
        let mut mask = String::new();
        input.read_line(&mut mask)?;
        let texts = Texts::read(&mut input)?;
        let mut output = io::stdout();
        let network = network::local().ok_or(io::ErrorKind::AddrNotAvailable)?;
        if network.open_wifi().ok_or(io::ErrorKind::AddrNotAvailable)? {
            writeln!(output, "{OPEN_WIFI}")?;
            return Ok(());
        }
        let server = server::Server::bind(network, &texts, mask.trim_end())?;
        writeln!(output, "{}\n{}", server.address()?, server.code())?;
        output.flush()?;
        if server.run(input, |served| network::local().as_ref() == Some(served)) {
            writeln!(output, "{}", server::SENT)?;
        }
        Ok::<_, io::Error>(())
    };
    i32::from(run().is_err())
}
