//! Embed discovered Fluent locale catalogs and installer language metadata.
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

fn is_valid_bcp47(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    for sub in parts {
        if !(1..=8).contains(&sub.len()) || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return false;
        }
    }
    true
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

#[derive(Default)]
struct LangMeta {
    label: Option<String>,
    posix: Option<String>,
    keyboard: Option<String>,
    timezone: Option<String>,
}

fn parse_languages_toml(path: &Path) -> (Vec<String>, BTreeMap<String, LangMeta>) {
    let mut order = Vec::new();
    let mut map: BTreeMap<String, LangMeta> = BTreeMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return (order, map);
    };
    let mut current: Option<String> = None;
    for raw in content.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let tag = rest.trim().trim_matches('"').to_owned();
            if !map.contains_key(&tag) {
                order.push(tag.clone());
                map.insert(tag.clone(), LangMeta::default());
            }
            current = Some(tag);
            continue;
        }
        if let (Some(tag), Some((k, v))) = (current.as_ref(), line.split_once('=')) {
            let key = k.trim();
            let val = v.trim().trim_matches('"').to_owned();
            if let Some(entry) = map.get_mut(tag) {
                match key {
                    "label" => entry.label = Some(val),
                    "posix" => entry.posix = Some(val),
                    "keyboard" => entry.keyboard = Some(val),
                    "timezone" => entry.timezone = Some(val),
                    _ => {}
                }
            }
        }
    }
    (order, map)
}

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let locales_dir = manifest_dir.join("assets/locales");
    let registry_path = locales_dir.join("languages.toml");
    println!("cargo:rerun-if-changed=assets/locales");
    println!("cargo:rerun-if-changed=assets/locales/languages.toml");

    let (registry_order, registry) = parse_languages_toml(&registry_path);

    let mut seen_lower = BTreeSet::new();
    let mut entries: Vec<(String, PathBuf)> = fs::read_dir(&locales_dir)
        .expect("read assets/locales")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("ftl") {
                return None;
            }
            let stem = path.file_stem()?.to_str()?.to_owned();
            if !is_valid_bcp47(&stem) {
                println!(
                    "cargo:warning=ignoring non-BCP-47 locale filename: {}",
                    path.display()
                );
                return None;
            }
            if !seen_lower.insert(stem.to_ascii_lowercase()) {
                println!("cargo:warning=ignoring duplicate locale tag: {stem}");
                return None;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            Some((stem, path))
        })
        .collect();
    entries.sort_by(|a, b| (a.0 != "en-US", &a.0).cmp(&(b.0 != "en-US", &b.0)));

    let mut out = format!(
        "const EMBEDDED_LOCALES: [(&str, &str); {}] = [\n",
        entries.len()
    );
    for (tag, path) in &entries {
        let path_str = path.to_str().expect("UTF-8 locale path");
        out.push_str(&format!("    ({tag:?}, include_str!({path_str:?})),\n"));
    }
    out.push_str("];\n");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("embedded_locales.rs"), out).expect("write embedded_locales.rs");

    // Generate selectable installer languages: registry entries first (preserving order,
    // including en-GB which overlays en-US), then any extra discovered .ftl tags.
    let mut lang_rows: Vec<(String, String, String, String)> = Vec::new();
    let mut included: BTreeSet<String> = BTreeSet::new();
    for tag in &registry_order {
        if let Some(meta) = registry.get(tag) {
            included.insert(tag.to_ascii_lowercase());
            let label = meta.label.clone().unwrap_or_else(|| tag.clone());
            let posix = meta
                .posix
                .clone()
                .unwrap_or_else(|| format!("{}.UTF-8", tag.replace('-', "_")));
            let kb = meta.keyboard.clone().unwrap_or_else(|| "us".to_owned());
            let tz = meta.timezone.clone().unwrap_or_else(|| "UTC".to_owned());
            lang_rows.push((label, posix, kb, tz));
        }
    }
    for (tag, _) in &entries {
        if included.insert(tag.to_ascii_lowercase()) {
            let posix = format!("{}.UTF-8", tag.replace('-', "_"));
            lang_rows.push((tag.clone(), posix, "us".to_owned(), "UTC".to_owned()));
        }
    }

    let mut langs_out = String::from(
        "pub(crate) const LANGUAGES: &[(&str, &str, &str, &str)] = &[\n",
    );
    for (label, posix, kb, tz) in &lang_rows {
        langs_out.push_str(&format!("    ({label:?}, {posix:?}, {kb:?}, {tz:?}),\n"));
    }
    langs_out.push_str("];\n");
    fs::write(out_dir.join("installer_languages.rs"), langs_out)
        .expect("write installer_languages.rs");
}
