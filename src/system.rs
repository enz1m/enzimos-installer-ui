// SPDX-License-Identifier: MIT
//! Disk discovery, regional choices, and installer execution.
//!
//! Sends the install answers over stdin and follows the live helper's progress.
//! Demo mode simulates the same screens without disk writes.

use crate::secret::Secret;
use std::path::PathBuf;
use std::time::Duration;
use zeroize::Zeroizing;

use iced::futures::{SinkExt, Stream};

const GIB: u64 = 1024 * 1024 * 1024;
const FALLBACK_MINIMUM: u64 = 34 * GIB;

fn minimum_disk_bytes() -> u64 {
    let output = crate::probe::run(crate::probe::request(
        "/usr/lib/enzimos-installer/enzimos-installer-native",
        &["storage-minimum"],
    ));
    output
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| serde_json::from_slice::<u64>(&out.stdout).ok())
        .filter(|&bytes| bytes > 0)
        .unwrap_or(FALLBACK_MINIMUM)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Disk {
    pub(crate) path: String,
    pub(crate) model: String,
    pub(crate) bytes: u64,
    minimum_bytes: u64,
    pub(crate) transport: String,
    pub(crate) removable: bool,
    pub(crate) sequence: u64,
    pub(crate) serial: String,
    pub(crate) has_no_partition_table: bool,
}

impl Disk {
    pub(crate) fn same_device(&self, other: &Disk) -> bool {
        self.path == other.path
            && self.sequence == other.sequence
            && self.bytes == other.bytes
            && self.minimum_bytes == other.minimum_bytes
            && self.model == other.model
            && self.serial == other.serial
    }
    /// The model, or None (the UI then names it by size).
    pub(crate) fn model(&self) -> Option<&str> {
        (!self.model.is_empty()).then_some(self.model.as_str())
    }

    pub(crate) fn virtual_disk(&self) -> bool {
        matches!(self.transport.as_str(), "virtio" | "")
    }

    /// Connection kind; "Internal" is translated by the UI.
    pub(crate) fn kind(&self) -> &str {
        match self.transport.as_str() {
            "nvme" => "NVMe SSD",
            "sata" | "ata" => "SATA",
            "usb" => "USB",
            "virtio" | "" => "Internal",
            other => other,
        }
    }

    pub(crate) fn minimum_gib(&self) -> String {
        self.minimum_bytes.div_ceil(GIB).to_string()
    }

    pub(crate) fn large_enough(&self) -> bool {
        self.bytes >= self.minimum_bytes
    }
}

/// Decimal size, as disk vendors label them ("512 GB").
pub(crate) fn human_size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value >= 100.0 || unit == 0 {
        format!(
            "{} {}",
            crate::i18n::decimal(&format!("{value:.0}")),
            units[unit]
        )
    } else {
        format!(
            "{} {}",
            crate::i18n::decimal(&format!("{value:.1}")),
            units[unit]
        )
    }
}

/// Idle, writable whole disks outside the installation medium.
pub(crate) fn disks(demo: bool) -> Vec<Disk> {
    let found = if demo {
        Vec::new()
    } else {
        discover().unwrap_or_default()
    };
    if found.is_empty() && demo {
        return vec![
            Disk {
                path: "/dev/nvme0n1".into(),
                model: "Samsung SSD 980 PRO".into(),
                bytes: 1_000_204_886_016,
                minimum_bytes: FALLBACK_MINIMUM,
                transport: "nvme".into(),
                removable: false,
                sequence: 1,
                serial: String::new(),
                has_no_partition_table: false,
            },
            Disk {
                path: "/dev/sda".into(),
                model: "WDC WD20EZAZ".into(),
                bytes: 2_000_398_934_016,
                minimum_bytes: FALLBACK_MINIMUM,
                transport: "sata".into(),
                removable: false,
                sequence: 2,
                serial: String::new(),
                has_no_partition_table: false,
            },
        ];
    }
    found
}

fn idle_disk(row: &serde_json::Value) -> bool {
    row["type"] == "disk"
        && idle_storage(row)
        && row["children"].as_array().is_none_or(|children| {
            children.iter().all(|partition| {
                partition["type"] == "part"
                    && idle_storage(partition)
                    && partition["children"].is_null()
            })
        })
}

fn idle_storage(row: &serde_json::Value) -> bool {
    row["ro"] == false
        && row["mountpoints"]
            .as_array()
            .is_none_or(|points| points.iter().all(|point| point.is_null() || point == ""))
}

fn has_no_partition_table(row: &serde_json::Value) -> bool {
    row.get("pttype").is_some_and(serde_json::Value::is_null)
        && row["children"].as_array().is_none_or(Vec::is_empty)
}

fn discover() -> Option<Vec<Disk>> {
    let minimum_bytes = minimum_disk_bytes();
    let medium = crate::probe::run(crate::probe::request(
        "/usr/bin/blkid",
        &["-L", "ENZIMOS_INSTALL"],
    ))
    .ok();
    let medium_disk = medium.filter(|out| out.status.success()).and_then(|out| {
        let part = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let parent = crate::probe::run(crate::probe::request(
            "/usr/bin/lsblk",
            &["-dno", "PKNAME", &part],
        ))
        .ok()?;
        let parent = String::from_utf8_lossy(&parent.stdout).trim().to_owned();
        Some(if parent.is_empty() {
            part
        } else {
            format!("/dev/{parent}")
        })
    });
    let out = crate::probe::run(crate::probe::request(
        "/usr/bin/lsblk",
        &[
            "-J",
            "-b",
            "--tree",
            "-o",
            "PATH,SIZE,MODEL,TRAN,RM,RO,TYPE,SERIAL,WWN,DISK-SEQ,MOUNTPOINTS,PTTYPE",
        ],
    ))
    .ok()?;
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let rows = json.get("blockdevices")?.as_array()?;
    let flag = |v: &serde_json::Value| {
        v.as_bool()
            .unwrap_or_else(|| v.as_str() == Some("1") || v.as_u64() == Some(1))
    };
    Some(
        rows.iter()
            .filter(|row| idle_disk(row))
            .filter_map(|row| {
                let path = row["path"].as_str()?.to_owned();
                if medium_disk.as_deref() == Some(path.as_str())
                    || path.starts_with("/dev/zram")
                    || path.starts_with("/dev/loop")
                {
                    return None;
                }
                Some(Disk {
                    sequence: row["disk-seq"].as_u64().filter(|sequence| *sequence > 0)?,
                    minimum_bytes,
                    has_no_partition_table: has_no_partition_table(row),
                    bytes: row["size"]
                        .as_u64()
                        .or_else(|| row["size"].as_str()?.parse().ok())?,
                    model: row["model"].as_str().unwrap_or("").trim().to_owned(),
                    transport: row["tran"].as_str().unwrap_or("").to_owned(),
                    removable: flag(&row["rm"]),
                    serial: [row["serial"].as_str(), row["wwn"].as_str()]
                        .into_iter()
                        .flatten()
                        .map(str::trim)
                        .find(|identity| !identity.is_empty())
                        .unwrap_or_default()
                        .to_owned(),
                    path,
                })
            })
            .collect(),
    )
}

// (label, locale, suggested keyboard layout (xkb), suggested time zone) on the welcome page.
include!(concat!(env!("OUT_DIR"), "/installer_languages.rs"));

pub(crate) use crate::keyboard::{KEYBOARDS, matches as matching_keyboards};

/// Switch the running compositor's keyboard layout (the installer's own session). Only
/// under Hyprland; other sessions (the preview on a desktop) keep their layout.
pub(crate) fn apply_keyboard(xkb: &'static str) {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    // Serialize changes so an earlier language suggestion cannot overwrite a later choice.
    static CHANGES: std::sync::OnceLock<std::sync::mpsc::Sender<&'static str>> =
        std::sync::OnceLock::new();
    let changes = CHANGES.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let control = std::env::var("ENZUI_HYPR_CONTROL_BIN")
                .unwrap_or_else(|_| "/usr/bin/hyprctl".into());
            for layout in receiver {
                let script = keyboard_config(layout);
                let request = crate::probe::request(&control, &["eval", &script]);
                if !crate::probe::run(request)
                    .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"ok")
                {
                    eprintln!("enzimos-installer-ui: could not activate keyboard {layout}");
                }
            }
        });
        sender
    });
    let _ = changes.send(xkb);
}

fn keyboard_config(xkb: &str) -> String {
    let model = if std::env::var("ENZIMOS_LAPIS_INSTALLER").as_deref() == Ok("1") {
        r#",kb_model="chromebook""#
    } else {
        ""
    };
    let (layout, variant) = xkb
        .split_once('(')
        .map_or((xkb, ""), |(l, v)| (l, v.trim_end_matches(')')));
    let paired = layout.contains(',');
    let options = if paired { "grp:alt_shift_toggle" } else { "" };
    let slot = if paired && !variant.is_empty() {
        ","
    } else {
        ""
    };
    format!(
        r#"hl.config({{input={{kb_layout="{layout}",kb_variant="{slot}{variant}",kb_options="{options}"{model}}}}}); return "ok""#
    )
}

/// Canonical time zones from the system tz database, sorted; a short fallback list.
pub(crate) fn time_zones() -> Vec<String> {
    let mut zones: Vec<String> = std::fs::read_to_string("/usr/share/zoneinfo/zone.tab")
        .map(|text| {
            text.lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| line.split('\t').nth(2).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if zones.is_empty() {
        zones = [
            "America/New_York",
            "America/Los_Angeles",
            "America/Sao_Paulo",
            "Europe/London",
            "Europe/Dublin",
            "Europe/Berlin",
            "Europe/Budapest",
            "Europe/Paris",
            "Asia/Tokyo",
            "Asia/Kolkata",
            "Australia/Sydney",
        ]
        .map(str::to_owned)
        .to_vec();
    }
    zones.push("UTC".to_owned());
    zones.sort();
    zones.dedup();
    zones
}

/// Country names are search metadata; the picker continues to display cities.
pub(crate) fn parse_zone_countries(
    zones: &str,
    countries: &str,
) -> std::collections::HashMap<String, String> {
    let countries: std::collections::HashMap<_, _> = countries
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .collect();
    zones
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let fields: Vec<_> = l.split('\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let names = fields[0]
                .split(',')
                .filter_map(|c| countries.get(c).copied())
                .collect::<Vec<_>>()
                .join(" · ");
            Some((fields[2].to_owned(), names))
        })
        .collect()
}

pub(crate) fn zone_countries() -> std::collections::HashMap<String, String> {
    parse_zone_countries(
        &std::fs::read_to_string("/usr/share/zoneinfo/zone.tab").unwrap_or_default(),
        &std::fs::read_to_string("/usr/share/zoneinfo/iso3166.tab").unwrap_or_default(),
    )
}

pub(crate) fn zone_matches(zone: &str, country: &str, local_city: &str, query: &str) -> bool {
    let haystack = format!("{} {country} {local_city}", zone.replace('_', " ")).to_lowercase();
    query
        .to_lowercase()
        .replace('_', " ")
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// "Europe/Budapest" -> ("Budapest", "Europe").
pub(crate) fn zone_parts(zone: &str) -> (String, Option<String>) {
    match zone.rsplit_once('/') {
        Some((region, city)) => (
            city.replace('_', " "),
            Some(region.replace('_', " ").replace('/', " · ")),
        ),
        None => (zone.to_owned(), None),
    }
}

// Match the backend's account validation.
pub(crate) fn valid_user(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c == '_')
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && !matches!(name, "root" | "greeter" | "nobody")
}

pub(crate) fn valid_host(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric())
        && name.len() <= 63
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub(crate) fn derive_user(full_name: &str) -> String {
    let first = full_name.split_whitespace().next().unwrap_or("");
    let mut out: String = first
        .chars()
        .filter_map(|c| {
            let c = fold(c).to_ascii_lowercase();
            (c.is_ascii_lowercase() || c.is_ascii_digit()).then_some(c)
        })
        .take(32)
        .collect();
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ő' | 'Ó' | 'Ö' | 'Ő' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ű' | 'Ú' | 'Ü' | 'Ű' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        'ß' => 's',
        other => other,
    }
}

/// Rough password guidance (the backend enforces nothing beyond non-empty).
pub(crate) fn strength(password: &str) -> (&'static str, f32) {
    let classes = [
        password.chars().any(|c| c.is_ascii_lowercase()),
        password.chars().any(|c| c.is_ascii_uppercase()),
        password.chars().any(|c| c.is_ascii_digit()),
        password.chars().any(|c| !c.is_ascii_alphanumeric()),
    ]
    .iter()
    .filter(|x| **x)
    .count();
    let score = password.chars().count() as f32 / 16.0 + classes as f32 * 0.12;
    match score {
        s if s < 0.5 => ("Weak", 0.25),
        s if s < 0.85 => ("Fair", 0.5),
        s if s < 1.2 => ("Good", 0.75),
        _ => ("Strong", 1.0),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) partition_plan: String,
    pub(crate) disk: String,
    pub(crate) disk_sequence: u64,
    pub(crate) encrypt: bool,
    pub(crate) passphrase: Secret,
    pub(crate) secure_boot: bool,
    pub(crate) recovery_key: Secret,
    pub(crate) hostname: String,
    pub(crate) user: String,
    pub(crate) full_name: String,
    pub(crate) password: Secret,
    pub(crate) timezone: String,
    pub(crate) locale: String,
    pub(crate) keymap: String,
    pub(crate) xkb: String,
    /// Skip reading the whole medium before installing (pacman still checks signatures).
    pub(crate) skip_media_check: bool,
    /// Bring the installed system to the newest versions over the network.
    pub(crate) update: bool,
}

impl Plan {
    /// The backend's answers format: one KEY=VALUE per line, no quoting.
    pub(crate) fn answers(&self) -> Result<Zeroizing<String>, String> {
        // Match the backend's input limits so invalid answers cannot reach the worker.
        let clean = |label: &str, value: &str| {
            if value.chars().any(char::is_control) {
                Err(format!(
                    "{label} contains a control character (for example a tab or line break)"
                ))
            } else {
                Ok(())
            }
        };
        for (label, value) in [
            ("Full name", self.full_name.as_str()),
            ("Password", self.password.as_str()),
            ("Passphrase", self.passphrase.as_str()),
        ] {
            clean(label, value)?;
        }
        if self.full_name.contains(':') || self.full_name.len() > 256 {
            return Err("Full name cannot contain ':' or exceed 256 bytes".into());
        }
        if self.password.len() >= 512 {
            return Err("Password is too long".into());
        }
        if self.encrypt && self.passphrase.len() > 1000 {
            return Err("Encryption passphrase is too long".into());
        }
        if !valid_host(&self.hostname) {
            return Err("Invalid computer name".into());
        }
        if !self.partition_plan.is_empty()
            && (self.partition_plan.len() != 64
                || !self.partition_plan.chars().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("Invalid partition plan".into());
        }
        let lines = vec![
            format!(
                "ENZIMOS_PARTITION_MODE={}",
                if self.partition_plan.is_empty() {
                    "erase"
                } else {
                    "alongside"
                }
            ),
            format!("ENZIMOS_PARTITION_PLAN={}", self.partition_plan),
            format!("ENZIMOS_DISK={}", self.disk),
            format!("ENZIMOS_DISK_SEQUENCE={}", self.disk_sequence),
            "ENZIMOS_ERASE_CONFIRM=yes".to_owned(),
            format!("ENZIMOS_HOSTNAME={}", self.hostname),
            format!("ENZIMOS_USER={}", self.user),
            format!("ENZIMOS_FULLNAME={}", self.full_name),
            format!(
                "ENZIMOS_ENCRYPT={}",
                if self.encrypt { "yes" } else { "no" }
            ),
            format!(
                "ENZIMOS_VERIFY_MEDIA={}",
                if self.skip_media_check { "no" } else { "yes" }
            ),
            format!("ENZIMOS_TIMEZONE={}", self.timezone),
            format!("ENZIMOS_LOCALE={}", self.locale),
            format!("ENZIMOS_KEYMAP={}", self.keymap),
            format!("ENZIMOS_XKB_LAYOUT={}", self.xkb),
            "ENZIMOS_FINISH=reboot".to_owned(),
        ];
        let capacity = lines.iter().map(|line| line.len() + 1).sum::<usize>()
            + self.password.len()
            + self.passphrase.len()
            + self.recovery_key.len()
            + 96;
        let mut body = Zeroizing::new(String::with_capacity(capacity));
        for line in lines {
            body.push_str(&line);
            body.push('\n');
        }
        body.push_str("ENZIMOS_PASSWORD=");
        body.push_str(&self.password);
        body.push('\n');
        if self.update {
            body.push_str("ENZIMOS_UPDATE=yes\n");
        }
        if self.encrypt {
            body.push_str("ENZIMOS_PASSPHRASE=");
            body.push_str(&self.passphrase);
            body.push('\n');
        }
        if self.secure_boot {
            body.push_str("ENZIMOS_SECURE_BOOT=yes\n");
        }
        if !self.recovery_key.is_empty() {
            body.push_str("ENZIMOS_RECOVERY_KEY=");
            body.push_str(&self.recovery_key);
            body.push('\n');
        }
        Ok(body)
    }
}

pub(crate) fn shim_secure_boot_available(demo: bool) -> bool {
    if demo {
        return std::env::var_os("ENZIMOS_INSTALLER_DEMO_SECURE_BOOT").is_some();
    }
    let vars = std::path::Path::new("/sys/firmware/efi/efivars");
    std::fs::read(vars.join("SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"))
        .is_ok_and(|bytes| bytes.len() == 5 && bytes[4] == 1)
        && vars
            .join("MokListRT-605dab50-e046-4300-abb6-3dd810dd8b23")
            .exists()
}

// Stage markers come from the installer and the package worker's journal.
pub(crate) const STAGES: &[(&str, &str)] = &[
    ("Checking the installer media", "checking the installation medium"),
    ("Preparing the disk", "creating the enzimOS layout"),
    (
        "Installing the system",
        "installing the offline package set",
    ),
    ("Setting up the desktop", "setting up the desktop"),
    ("Installing apps", "installing apps"),
    ("Finishing up", "installing the boot loader"),
    // Only when the update is on; see `UpdateStep`.
    ("Installing updates", ""),
];

/// Expected seconds per visible stage: paces the progress bar within a stage.
pub(crate) const STAGE_SECONDS: [f32; 7] = [30.0, 30.0, 120.0, 70.0, 60.0, 60.0, 300.0];

/// The stages of an installation with or without the update.
pub(crate) fn stages(update: bool) -> usize {
    STAGES.len() - usize::from(!update)
}

/// Whether the installer on this medium can update the installed system.
pub(crate) fn update_available(demo: bool) -> bool {
    demo || std::path::Path::new("/usr/lib/enzimos-installer/enzimos-installer-native").is_file()
}

/// Creating this file makes the installer skip the rest of the update.
fn skip_update_file() -> std::io::Result<PathBuf> {
    let user = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self")?);
    Ok(format!("/run/user/{user}/enzimos-installer-skip-update").into())
}

pub(crate) fn skip_update() -> std::io::Result<()> {
    std::fs::write(skip_update_file()?, "")
}

fn forget_skipped_update() {
    if let Ok(path) = skip_update_file() {
        let _ = std::fs::remove_file(path);
    }
}

/// The first stage only checks the medium when the user asked for the check;
/// otherwise it is the short admission before the disk is touched.
pub(crate) fn stage_label(stage: usize, check_media: bool) -> &'static str {
    match stage {
        0 if !check_media => "Getting ready",
        _ => STAGES[stage.min(STAGES.len() - 1)].0,
    }
}

/// What the installer is doing within a stage, read from the worker's detail lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Activity {
    MediaFiles { done: u64, total: u64 },
    /// Bytes of the medium read so far, which keeps moving through large files.
    MediaBytes { done: u64, total: u64 },
    Signatures { done: u64, total: u64 },
    AppSources,
    Apps { count: u64, enzimos: bool },
    CheckingApps,
    AppGraphics,
    Store,
    DefaultApps,
    /// Megabytes the running app transaction has written so far.
    Written(u64),
    Update(UpdateStep),
}

/// Steps of the update after the installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateStep {
    Checking,
    Downloading { done: u64, total: u64 },
    Installing,
    Finishing,
    /// Too short to skip.
    Switching,
    Apps,
}

/// How the update after the installation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateResult {
    Current,
    AppsLater,
    /// The system has the versions from the medium, for this reason.
    Later(&'static str),
}

const UPDATE_STAGE: &str = "ENZIMOS_UPDATE_STAGE ";

fn update_step(line: &str) -> Option<UpdateStep> {
    Some(match line.strip_prefix(UPDATE_STAGE)? {
        "checking" => UpdateStep::Checking,
        "installing" => UpdateStep::Installing,
        "finishing" => UpdateStep::Finishing,
        "switching" => UpdateStep::Switching,
        "apps" => UpdateStep::Apps,
        other => {
            let (done, total) = other.strip_prefix("downloading ")?.split_once(' ')?;
            UpdateStep::Downloading {
                done: done.parse().ok()?,
                total: total.parse().ok()?,
            }
        }
    })
}

pub(crate) fn update_result(line: &str) -> Option<UpdateResult> {
    Some(match line.strip_prefix("ENZIMOS_UPDATE_RESULT ")? {
        "current" => UpdateResult::Current,
        "apps-later" => UpdateResult::AppsLater,
        other => UpdateResult::Later(match other.strip_prefix("later ")? {
            "skipped" => "You skipped the update.",
            "network" => "The updates could not be downloaded.",
            "clock" => "This computer's clock is wrong.",
            "space" => "There is not enough space on the disk.",
            "off" => "Updates during installation are turned off at the moment.",
            _ => UPDATE_FAILED,
        }),
    })
}

pub(crate) const UPDATE_FAILED: &str =
    "The updates could not be installed. Your new system was not changed.";

impl Activity {
    /// Completed share of the stage, when the activity carries real counts.
    pub(crate) fn fraction(self) -> Option<f32> {
        let share = |done: u64, total: u64| (done.min(total) as f32) / (total.max(1) as f32);
        match self {
            // File digests take most of the check; signatures follow.
            Self::MediaFiles { done, total } | Self::MediaBytes { done, total } => {
                Some(0.8 * share(done, total))
            }
            Self::Signatures { done, total } => Some(0.8 + 0.2 * share(done, total)),
            Self::Update(step) => Some(match step {
                UpdateStep::Checking => 0.0,
                UpdateStep::Downloading { done, total } => 0.05 + 0.45 * share(done, total),
                UpdateStep::Installing => 0.5,
                UpdateStep::Finishing => 0.7,
                UpdateStep::Switching => 0.8,
                UpdateStep::Apps => 0.85,
            }),
            _ => None,
        }
    }
}

fn counted(text: &str, prefix: &str, suffix: &str) -> Option<(u64, u64)> {
    let (done, total) = text
        .strip_prefix(prefix)?
        .strip_suffix(suffix)?
        .split_once('/')?;
    let (done, total) = (done.parse().ok()?, total.parse().ok()?);
    (done <= total).then_some((done, total))
}

pub(crate) fn activity_of(line: &str) -> Option<Activity> {
    let text = line.trim();
    if let Some(step) = update_step(text) {
        return Some(Activity::Update(step));
    }
    let text = text.strip_prefix("==> ").unwrap_or(text);
    if let Some((done, total)) = text
        .strip_prefix("checked ")
        .and_then(|rest| rest.split_once(" files, "))
        .and_then(|(_, bytes)| counted(bytes, "", " bytes on the medium"))
    {
        return Some(Activity::MediaBytes { done, total });
    }
    if let Some((done, total)) = counted(text, "checked ", " files on the medium") {
        return Some(Activity::MediaFiles { done, total });
    }
    if let Some((done, total)) = counted(text, "verified ", " packages") {
        return Some(Activity::Signatures { done, total });
    }
    if let Some(total) = text
        .strip_prefix("verifying ")
        .and_then(|rest| rest.strip_suffix(" package signatures"))
        .and_then(|n| n.parse().ok())
    {
        return Some(Activity::Signatures { done: 0, total });
    }
    if let Some(count) = text
        .strip_prefix("installing ")
        .and_then(|rest| rest.strip_suffix(" apps from Flathub"))
        .and_then(|n| n.parse().ok())
    {
        return Some(Activity::Apps {
            count,
            enzimos: false,
        });
    }
    if let Some(count) = text
        .strip_prefix("installing ")
        .and_then(|rest| rest.strip_suffix(" enzimOS apps"))
        .and_then(|n| n.parse().ok())
    {
        return Some(Activity::Apps {
            count,
            enzimos: true,
        });
    }
    if let Some(megabytes) = text
        .strip_prefix("still installing: ")
        .and_then(|rest| rest.split_once(" MB written"))
        .and_then(|(n, _)| n.parse().ok())
    {
        return Some(Activity::Written(megabytes));
    }
    match text {
        "adding the app sources" => Some(Activity::AppSources),
        "checking the installed apps" => Some(Activity::CheckingApps),
        "adding graphics support for apps" => Some(Activity::AppGraphics),
        "setting up the Store" => Some(Activity::Store),
        "setting default apps" => Some(Activity::DefaultApps),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Progress {
    Stage(usize),
    Line(String),
    Done,
    CleanupIncomplete,
    Failed(InstallFailure),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InstallFailure {
    pub(crate) detail: String,
    pub(crate) restart_required: bool,
}

impl From<String> for InstallFailure {
    fn from(detail: String) -> Self {
        Self {
            detail,
            restart_required: false,
        }
    }
}

impl From<&str> for InstallFailure {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}

pub(crate) fn stage_of(line: &str) -> Option<usize> {
    if update_step(line.trim_end()).is_some() {
        return Some(STAGES.len() - 1);
    }
    let step = line.strip_prefix("==> ")?;
    STAGES
        .iter()
        .position(|(_, needle)| !needle.is_empty() && step.contains(needle))
}

const DEMO_MOK_SHA1: &str = "00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff:00:11:22:33";

/// Runs the installation (or its simulation) and reports progress.
pub(crate) fn install(plan: Plan, demo: bool) -> impl Stream<Item = Progress> {
    iced::stream::channel(
        64,
        async move |mut out: iced::futures::channel::mpsc::Sender<Progress>| {
            let result: Result<bool, InstallFailure> = if demo {
                if plan.secure_boot {
                    let _ = out
                        .send(Progress::Line(format!("ENZIMOS_MOK_SHA1 {DEMO_MOK_SHA1}")))
                        .await;
                }
                forget_skipped_update();
                let done = simulate(&mut out, !plan.skip_media_check).await;
                if done.is_ok() && plan.update {
                    simulate_update(&mut out).await;
                }
                done.map(|()| false).map_err(Into::into)
            } else {
                run_backend(&plan, &mut out).await
            };
            let _ = out
                .send(match result {
                    Ok(false) => Progress::Done,
                    Ok(true) => Progress::CleanupIncomplete,
                    Err(error) => Progress::Failed(error),
                })
                .await;
        },
    )
}

async fn simulate(
    out: &mut iced::futures::channel::mpsc::Sender<Progress>,
    check_media: bool,
) -> Result<(), String> {
    if check_media {
        let _ = out
            .send(Progress::Line("==> checking the installation medium".into()))
            .await;
        for done in (100..=2000_u64).step_by(100) {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let bytes = done * 1_450_000;
            let _ = out
                .send(Progress::Line(format!(
                    "    checked {done}/2000 files, {bytes}/2900000000 bytes on the medium"
                )))
                .await;
        }
        let _ = out
            .send(Progress::Line("==> verifying 455 package signatures".into()))
            .await;
        for done in (50..=450).step_by(50) {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = out
                .send(Progress::Line(format!("    verified {done}/455 packages")))
                .await;
        }
    }
    let detail: &[&[&str]] = &[
        &[
            "wipefs: all signatures removed",
            "GPT: BIOS boot, 1 GiB EFI system, root",
            "LUKS2: formatting the root partition",
            "Btrfs: creating @, @home, @snapshots, @swap",
        ],
        &[
            "verifying 455 signed packages",
            "installing linux, linux-lts, systemd, mesa…",
            "installing NetworkManager, PipeWire, BlueZ, fwupd…",
            "running package hooks",
        ],
        &[
            "importing the enzimOS signing keys",
            "three-master Arch keyring quorum: verified",
        ],
        &[
            "locale, keyboard and time zone",
            "firewall zones, NetworkManager, chrony (NTS)",
        ],
        &["administrator account created; root login locked"],
        &["system and home history configured"],
        &[
            "mkinitcpio: regular and LTS kernels",
            "rEFInd (UEFI) and Limine (BIOS)",
        ],
        &["greetd with the enzUI greeter", "enzUI shell on Hyprland"],
        &[
            "    adding the app sources",
            "    installing 14 apps from Flathub",
            "    still installing: 412 MB written after 15 s",
            "    still installing: 893 MB written after 30 s",
            "    checking the installed apps",
            "    setting default apps",
        ],
        &[
            "scheduling the recovery image for the first boot",
            "syncing disks",
        ],
    ];
    for (index, lines) in detail.iter().enumerate() {
        let _ = out
            .send(Progress::Stage([1, 2, 2, 3, 3, 3, 3, 3, 4, 5][index]))
            .await;
        for line in *lines {
            tokio::time::sleep(Duration::from_millis(1400)).await;
            let _ = out.send(Progress::Line((*line).to_owned())).await;
        }
        tokio::time::sleep(Duration::from_millis(900)).await;
    }
    Ok(())
}

async fn simulate_update(out: &mut iced::futures::channel::mpsc::Sender<Progress>) {
    let _ = out.send(Progress::Stage(STAGES.len() - 1)).await;
    let downloads = (0..=20).map(|part| format!("downloading {} 1240000000", part * 62_000_000));
    let steps = std::iter::once("checking".to_owned())
        .chain(downloads)
        .chain(["installing", "finishing", "switching", "apps"].map(str::to_owned));
    let mut result = "current";
    for step in steps {
        let _ = out
            .send(Progress::Line(format!("{UPDATE_STAGE}{step}")))
            .await;
        let wait = if step.starts_with("downloading") {
            300
        } else {
            3000
        };
        tokio::time::sleep(Duration::from_millis(wait)).await;
        if skip_update_file().is_ok_and(|path| path.exists()) {
            result = if step == "apps" {
                "apps-later"
            } else {
                "later skipped"
            };
            break;
        }
    }
    let _ = out
        .send(Progress::Line(format!("ENZIMOS_UPDATE_RESULT {result}")))
        .await;
}

/// The live medium's root helper (the UI's user may run exactly this through sudo).
pub(crate) const UI_INSTALL_HELPER: &str = "/usr/lib/enzimos-installer/ui-install.sh";

fn is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0)
}

async fn run_backend(
    plan: &Plan,
    out: &mut iced::futures::channel::mpsc::Sender<Progress>,
) -> Result<bool, InstallFailure> {
    use std::io::Write as _;

    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(log_path())
        .map_err(|error| format!("Cannot open {}: {error}", log_path().display()))?;
    writeln!(log, "\n=== Installation attempt ===").map_err(log_error)?;
    run_worker(plan, out, &mut log)
        .await
        .map_err(|mut failure| {
            if let Err(error) = writeln!(log, "{}", failure.detail) {
                failure.detail.push('\n');
                failure.detail.push_str(&log_error(error));
            }
            failure
        })
}

fn log_error(error: std::io::Error) -> String {
    format!("Cannot write {}: {error}", log_path().display())
}

pub(crate) fn log_answers(
    answers: &str,
    secrets: &[&str],
    log: &mut impl std::io::Write,
) -> std::io::Result<()> {
    for line in answers.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(
            key,
            "ENZIMOS_PASSWORD" | "ENZIMOS_PASSPHRASE" | "ENZIMOS_RECOVERY_KEY"
        ) {
            writeln!(
                log,
                "{key}={}",
                crate::backend_output::redact(value, secrets)
            )?;
        }
    }
    Ok(())
}

async fn run_worker(
    plan: &Plan,
    out: &mut iced::futures::channel::mpsc::Sender<Progress>,
    log: &mut std::fs::File,
) -> Result<bool, InstallFailure> {
    use std::io::Write as _;
    use tokio::io::AsyncWriteExt as _;
    let secrets = [
        plan.password.as_str(),
        plan.passphrase.as_str(),
        plan.recovery_key.as_str(),
    ];
    let answers = plan.answers()?;
    log_answers(&answers, &secrets, log).map_err(log_error)?;
    let mut command = if is_root() {
        tokio::process::Command::new(UI_INSTALL_HELPER)
    } else {
        let mut sudo = tokio::process::Command::new("/usr/bin/sudo");
        sudo.args(["-n", UI_INSTALL_HELPER]);
        sudo
    };
    forget_skipped_update();
    let mut child = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start the installer: {error}"))?;
    let mut stdin = child.stdin.take().ok_or("installer input unavailable")?;
    let input_error = stdin.write_all(answers.as_bytes()).await.err();
    drop(stdin);
    drop(answers);
    let stdout = child.stdout.take().ok_or("installer output unavailable")?;
    let stderr = child.stderr.take().ok_or("installer output unavailable")?;
    let mut lines = crate::backend_output::Lines::new(stdout);
    let mut errors = crate::backend_output::Lines::new(stderr);
    let mut cleanup_incomplete = false;
    let mut storage_write_started = false;
    let mut last = String::new();
    let mut last_error = String::new();
    let mut failure = None;
    let mut write_error = None;
    let mut passed = false;
    // The backend can emit the failure reason after closing stdout.
    let (mut out_open, mut err_open) = (true, true);
    let mut exit_status = None;
    let mut grace = Box::pin(tokio::time::sleep(Duration::from_secs(86400 * 365)));
    while out_open || err_open {
        tokio::select! {
            // A daemon started by a package hook may inherit the pipes and keep
            // them open; stop reading shortly after the backend itself exits.
            status = child.wait(), if exit_status.is_none() => {
                exit_status = Some(status.map_err(|e| e.to_string())?);
                grace.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(5));
            },
            () = &mut grace => break,
            line = lines.next_line(&secrets), if out_open => match line {
                Ok(Some(line)) => {
                    if let Err(error) = writeln!(log, "{}", line.text) {
                        write_error.get_or_insert(error);
                    }
                    passed |= line.passed;
                    storage_write_started |= line.storage_write_started;
                    cleanup_incomplete |= line.cleanup_incomplete;
                    if let Some(stage) = line.stage { let _ = out.send(Progress::Stage(stage)).await; }
                    if !line.text.trim().is_empty() { last = line.text.clone(); let _ = out.send(Progress::Line(line.text)).await; }
                }
                _ => out_open = false,
            },
            line = errors.next_line(&secrets), if err_open => match line {
                Ok(Some(line)) => {
                    if let Err(error) = writeln!(log, "{}", line.text) {
                        write_error.get_or_insert(error);
                    }
                    if line.failure {
                        failure = Some(line.text.clone());
                    }
                    if let Some(stage) = line.stage { let _ = out.send(Progress::Stage(stage)).await; }
                    if !line.text.trim().is_empty() {
                        last_error = line.text.clone();
                        let _ = out.send(Progress::Line(line.text)).await;
                    }
                },
                _ => err_open = false,
            },
        }
    }
    if let Some(error) = write_error {
        let _ = out.send(Progress::Line(log_error(error))).await;
    }
    if let Some(reason) = failure {
        last = reason;
    } else if !last_error.is_empty() {
        last = last_error;
    }
    let status = match exit_status {
        Some(status) => status,
        None => child.wait().await.map_err(|error| InstallFailure {
            detail: error.to_string(),
            restart_required: storage_write_started,
        })?,
    };
    // What fails after the installation passed belongs to the update.
    if passed || (status.success() && cleanup_incomplete) {
        Ok(cleanup_incomplete)
    } else {
        Err(InstallFailure {
            detail: if last.is_empty() {
                input_error.map_or_else(
                    || format!("Installer exited with {status}"),
                    |error| format!("Cannot pass the answers: {error}"),
                )
            } else {
                last
            },
            restart_required: storage_write_started,
        })
    }
}

pub(crate) async fn power(restart: bool) -> Result<(), String> {
    let action = if restart { "reboot" } else { "poweroff" };
    const LIVE_POWER: &str = "/usr/lib/enzimos-installer/ui-power.sh";
    let helper = std::path::Path::new(LIVE_POWER).is_file();
    let executable = if helper {
        LIVE_POWER
    } else {
        "/usr/bin/systemctl"
    };
    let mut command = if is_root() {
        tokio::process::Command::new(executable)
    } else {
        let mut sudo = tokio::process::Command::new("/usr/bin/sudo");
        sudo.args(["-n", "--", executable]);
        sudo
    };
    if !helper {
        command.args(["--no-block", "--no-wall"]);
    }
    let output = command
        .arg(action)
        .output()
        .await
        .map_err(|error| format!("{action}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{action}: {}",
        if stderr.trim().is_empty() {
            output.status.to_string()
        } else {
            stderr.trim().to_owned()
        }
    ))
}

pub(crate) fn log_path() -> PathBuf {
    PathBuf::from("/run/enzimos-install.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_refuse_line_breaks() {
        let mut plan = Plan {
            disk: "/dev/vda".into(),
            disk_sequence: 7,
            hostname: "enzimos".into(),
            password: "a\nENZIMOS_DISK=/dev/sdb".into(),
            ..Plan::default()
        };
        assert!(plan.answers().is_err());
        plan.password = "secret".into();
        let text = plan.answers().unwrap();
        assert!(text.contains("ENZIMOS_ENCRYPT=no\n") && !text.contains("PASSPHRASE"));
        assert!(text.contains("ENZIMOS_VERIFY_MEDIA=yes\n"));
        assert!(text.contains("ENZIMOS_DISK_SEQUENCE=7\n"));
    }

    #[test]
    fn answer_log_omits_all_secret_fields_and_redacts_values() {
        let answers = "ENZIMOS_HOSTNAME=fixture\nENZIMOS_FULLNAME=private-password\nENZIMOS_PASSWORD=private-password\nENZIMOS_PASSPHRASE=private-phrase\nENZIMOS_RECOVERY_KEY=private-key\n";
        let mut log = Vec::new();
        log_answers(
            answers,
            &["private-password", "private-phrase", "private-key"],
            &mut log,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(log).unwrap(),
            "ENZIMOS_HOSTNAME=fixture\nENZIMOS_FULLNAME=[redacted]\n"
        );
    }

    #[test]
    fn discovery_excludes_mounted_partitions_and_storage_mappings() {
        let mut row = serde_json::json!({"type":"disk","ro":false,"mountpoints":[null],
            "children":[{"type":"part","ro":false,"mountpoints":[null]}]});
        assert!(idle_disk(&row));
        row["children"][0]["mountpoints"][0] = serde_json::json!("[SWAP]");
        assert!(!idle_disk(&row));
        row["children"][0]["mountpoints"][0] = serde_json::Value::Null;
        row["children"][0]["children"] = serde_json::json!([{"type":"crypt"}]);
        assert!(!idle_disk(&row));
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PartitionChoice {
    pub(crate) id: String,
    pub(crate) bytes: u64,
}
pub(crate) async fn partition_choices(
    disk: String,
    demo: bool,
) -> (String, Result<Vec<PartitionChoice>, String>) {
    if demo {
        return (
            disk,
            Ok(vec![PartitionChoice {
                id: "a".repeat(64),
                bytes: 64 * 1024 * 1024 * 1024,
            }]),
        );
    }
    let result = async {
        let out = crate::probe::run_async(crate::probe::request(
            "/usr/bin/sudo",
            &["-n", "/usr/lib/enzimos-installer/ui-partition.sh", &disk],
        ))
        .await?;
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .map_err(|_| "Cannot inspect this disk.".to_owned())?;
        if !out.status.success() {
            return Err(v["error"]
                .as_str()
                .unwrap_or("Disk inspection failed.")
                .to_owned());
        }
        if v["uefi"] != true {
            return Err(
                "Restart the installer in UEFI mode to install alongside another system.".into(),
            );
        }
        Ok(v["plans"]
            .as_array()
            .ok_or("Invalid partition response")?
            .iter()
            .filter(|p| p["shrink"].is_null())
            .filter_map(|p| {
                Some(PartitionChoice {
                    id: p["id"].as_str()?.to_owned(),
                    bytes: p["size"].as_u64()? * p["sector"].as_u64()?,
                })
            })
            .collect())
    }
    .await;
    (disk, result)
}
