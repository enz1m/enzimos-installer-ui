//! Remote help from the local network: SSH through the live medium's helper,
//! screen sharing over VNC from the installer's own session. Both start off,
//! accept only private and link-local addresses, and forget their passwords
//! when turned off.

use enzui_services::process_transport::{ProcessRequest, StdinPolicy};
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Ssh,
    Vnc,
}

/// How to reach this computer while remote help is on.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) user: String,
    pub(crate) password: String,
    pub(crate) port: u16,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) menu: bool,
    pub(crate) dialog: Option<Kind>,
    pub(crate) ssh: Option<Access>,
    pub(crate) vnc: Option<Access>,
    pub(crate) busy: Option<Kind>,
    pub(crate) error: String,
    /// This computer's addresses on the local network, newest first checked.
    pub(crate) addresses: Vec<String>,
}

impl State {
    pub(crate) fn access(&self, kind: Kind) -> Option<&Access> {
        match kind {
            Kind::Ssh => self.ssh.as_ref(),
            Kind::Vnc => self.vnc.as_ref(),
        }
    }
}

const VNC_PORT: u16 = 5900;
static VNC: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// Private and link-local IPv4 addresses, which only the local network reaches.
pub(crate) fn local_addresses(demo: bool) -> Vec<String> {
    if demo {
        return if std::env::var_os("ENZIMOS_INSTALLER_DEMO_OFFLINE").is_some() {
            Vec::new()
        } else {
            vec!["192.168.1.42".into()]
        };
    }
    let Ok(output) = std::process::Command::new("/usr/bin/ip")
        .args(["-4", "-o", "addr", "show", "scope", "global"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            line.split_whitespace()
                .skip_while(|word| *word != "inet")
                .nth(1)
                .and_then(|address| address.split('/').next())
                .map(str::to_owned)
        })
        .filter(|address| private(address))
        .collect()
}

fn private(address: &str) -> bool {
    match address.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_private() || ip.is_link_local(),
        Err(_) => false,
    }
}

/// Turn one kind of remote help on or off; `Ok(None)` once it is off.
pub(crate) async fn switch(
    demo: bool,
    kind: Kind,
    on: bool,
    address: Option<String>,
) -> Result<Option<Access>, String> {
    if demo {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        return Ok(on.then(|| match kind {
            Kind::Ssh => Access {
                user: "enzimos-help".into(),
                password: code(6, b"abcdefghjkmnpqrstuvwxyz23456789"),
                port: 22,
            },
            Kind::Vnc => Access {
                user: String::new(),
                password: code(6, b"0123456789"),
                port: VNC_PORT,
            },
        }));
    }
    match (kind, on) {
        (Kind::Ssh, on) => ssh(on).await,
        (Kind::Vnc, false) => {
            stop_vnc();
            Ok(None)
        }
        (Kind::Vnc, true) => {
            let address = address.ok_or("Connect to a network first.")?;
            tokio::task::spawn_blocking(move || start_vnc(&address))
                .await
                .map_err(|_| "Screen sharing could not start.".to_owned())?
                .map(Some)
        }
    }
}

async fn ssh(on: bool) -> Result<Option<Access>, String> {
    let request = ProcessRequest::new(
        "/usr/bin/sudo",
        StdinPolicy::Null,
        16 * 1024,
        16 * 1024,
        std::time::Duration::from_secs(30),
    )
    .args([
        "-n",
        "/usr/lib/enzimos-installer/ui-remote.sh",
        if on { "ssh-on" } else { "ssh-off" },
    ])
    .inherit_environment();
    let output = crate::probe::run_async(request).await?;
    let reply: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Remote help over SSH is unavailable.".to_owned())?;
    if reply["on"] != true {
        return Ok(None);
    }
    Ok(Some(Access {
        user: reply["user"].as_str().unwrap_or_default().into(),
        password: reply["password"].as_str().unwrap_or_default().into(),
        port: reply["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .unwrap_or(22),
    }))
}

fn vnc_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|dir| PathBuf::from(dir).join("enzimos-remote-vnc"))
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| "Screen sharing could not start.".to_owned())
}

/// Serve this session's screen on `address` with a new password. The server
/// runs as the installer's own user, so it can see only this session.
fn start_vnc(address: &str) -> Result<Access, String> {
    let failed = |_| "Screen sharing could not start.".to_owned();
    stop_vnc();
    let dir = vnc_dir()?;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(failed)?;
    let key = dir.join("rsa_key");
    let status = std::process::Command::new("/usr/bin/ssh-keygen")
        .args([
            "-q", "-m", "pem", "-t", "rsa", "-b", "3072", "-N", "", "-C", "", "-f",
        ])
        .arg(&key)
        .stdin(std::process::Stdio::null())
        .status()
        .map_err(failed)?;
    if !status.success() {
        return Err("Screen sharing could not start.".into());
    }
    let password = code(6, b"0123456789");
    let config = dir.join("config");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&config)
        .map_err(failed)?;
    // RSA-AES for viewers that support it; plain VNC passwords too, because
    // many viewers have nothing else and this only runs on the local network.
    write!(
        file,
        "address={address}\nport={VNC_PORT}\nenable_auth=true\nusername=enzimos\npassword={password}\nrsa_private_key_file={}\nallow_broken_crypto=true\nrelax_encryption=true\n",
        key.display()
    )
    .map_err(failed)?;
    drop(file);
    // A private control socket, so another server in this session cannot block it.
    let mut child = std::process::Command::new("/usr/bin/wayvnc")
        .arg("--config")
        .arg(&config)
        .arg("--socket")
        .arg(dir.join("control"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(failed)?;
    std::thread::sleep(std::time::Duration::from_millis(600));
    if child.try_wait().map_err(failed)?.is_some() {
        remove_vnc_files();
        return Err("Screen sharing could not start.".into());
    }
    *VNC.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(child);
    Ok(Access {
        user: "enzimos".into(),
        password,
        port: VNC_PORT,
    })
}

/// Stop screen sharing, including a server an earlier run of the installer
/// left behind, and delete its password and key.
pub(crate) fn stop_vnc() {
    if let Some(mut child) = VNC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
    if let Ok(dir) = vnc_dir()
        && dir.join("control").exists()
    {
        let _ = std::process::Command::new("/usr/bin/wayvncctl")
            .arg("--socket")
            .arg(dir.join("control"))
            .arg("wayvnc-exit")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    remove_vnc_files();
}

fn remove_vnc_files() {
    if let Ok(dir) = vnc_dir() {
        for name in ["config", "rsa_key", "rsa_key.pub", "control"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let _ = std::fs::remove_dir(dir);
    }
}

/// `length` characters drawn uniformly from `alphabet`.
fn code(length: usize, alphabet: &[u8]) -> String {
    let mut out = String::with_capacity(length);
    let Ok(mut random) = std::fs::File::open("/dev/urandom") else {
        return out;
    };
    let limit = 256 - 256 % alphabet.len();
    let mut byte = [0u8; 1];
    while out.len() < length {
        if random.read_exact(&mut byte).is_err() {
            break;
        }
        if usize::from(byte[0]) < limit {
            out.push(char::from(alphabet[usize::from(byte[0]) % alphabet.len()]));
        }
    }
    out
}
