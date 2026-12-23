//! Which of this computer's addresses a phone on the same network can reach.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::Path;
use std::process::{Command, Stdio};

/// An own address and the network it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Network {
    pub(crate) address: Ipv4Addr,
    pub(crate) mask: Ipv4Addr,
    pub(crate) interface: String,
    /// How often the interface was connected or disconnected. Another Wi-Fi can give the same address.
    pub(crate) changes: String,
}

impl Network {
    pub(crate) fn contains(&self, other: Ipv4Addr) -> bool {
        self.address.to_bits() & self.mask.to_bits() == other.to_bits() & self.mask.to_bits()
    }

    /// Whether this is a Wi-Fi without a password or with a kind of protection that is easy to
    /// break. `None` when that can't be told.
    pub(crate) fn open_wifi(&self) -> Option<bool> {
        let ask = |arguments: &[&str]| {
            let answer = Command::new("/usr/bin/nmcli")
                .args(arguments)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|answer| answer.status.success())?;
            Some(String::from_utf8(answer.stdout).ok()?.trim().to_owned())
        };
        if !Path::new("/sys/class/net")
            .join(&self.interface)
            .join("phy80211")
            .exists()
        {
            return Some(false);
        }
        let connection = ask(&["-g", "GENERAL.CON-UUID", "device", "show", &self.interface])?;
        if connection.is_empty() {
            return None;
        }
        let protection = "802-11-wireless-security.key-mgmt";
        let protection = ask(&["-g", protection, "connection", "show", "uuid", &connection])?;
        Some(!(protection.starts_with("wpa-") || protection == "sae"))
    }
}

struct Route<'a> {
    interface: &'a str,
    destination: Ipv4Addr,
    gateway: Ipv4Addr,
    metric: u32,
    mask: Ipv4Addr,
}

fn routes(table: &str) -> impl Iterator<Item = Route<'_>> {
    table.lines().skip(1).filter_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let address = |index: usize| {
            let raw = u32::from_str_radix(fields.get(index)?, 16).ok()?;
            Some(Ipv4Addr::from(raw.to_ne_bytes()))
        };
        Some(Route {
            interface: fields.first()?,
            destination: address(1)?,
            gateway: address(2)?,
            metric: fields.get(6)?.parse().ok()?,
            mask: address(7)?,
        })
    })
}

/// The private address on the network of the default route. Tunnels are not Ethernet or Wi-Fi, and
/// a public address is not a home network.
pub(crate) fn local() -> Option<Network> {
    let table = std::fs::read_to_string("/proc/net/route").ok()?;
    let default = routes(&table)
        .filter(|route| route.mask.is_unspecified() && !route.gateway.is_unspecified())
        .min_by_key(|route| route.metric)?;
    let interface = Path::new("/sys/class/net").join(default.interface);
    let kind = std::fs::read_to_string(interface.join("type")).ok()?;
    // Some tunnels look like Ethernet.
    if kind.trim() != "1" || interface.join("tun_flags").exists() {
        return None;
    }
    let changes = std::fs::read_to_string(interface.join("carrier_changes")).ok()?;
    // Connecting a datagram socket only looks up the route.
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((default.gateway, 9)).ok()?;
    let std::net::IpAddr::V4(address) = probe.local_addr().ok()?.ip() else {
        return None;
    };
    let mask = routes(&table)
        .filter(|route| {
            route.interface == default.interface
                && route.gateway.is_unspecified()
                && !route.mask.is_unspecified()
        })
        .find(|route| address.to_bits() & route.mask.to_bits() == route.destination.to_bits())?
        .mask;
    address.is_private().then(|| Network {
        address,
        mask,
        interface: default.interface.to_owned(),
        changes,
    })
}
