//! The shipped plugin catalog embedded in the `drip` binary at build time.

use crate::plugin::record::{Source, sha256_hex};
use crate::plugin::safety::validate_name;
use drip_compiler::read_once;
use drip_compiler::tree::{Expr, ExprKind, ItemKind, Piece};
use drip_release::{Manifest, Permission, Plugin as NativeMeta, asks_user, line_for};
use std::collections::{BTreeMap, BTreeSet};

/// Every file under root `plugins/` embedded at build time: `(rel_path, bytes)`.
const EMBEDDED: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/plugins.rs"));

/// Static metadata for each shipped plugin. Every file in `plugins/` must belong to exactly one entry here.
struct Spec {
    name: &'static str,
    about: &'static str,
    deps: &'static [&'static str],
    extras: &'static [&'static str],
    notes: &'static [&'static str],
}

const SPECS: &[Spec] = &[
    Spec {
        name: "ago",
        about: "Relative time in words, such as 5 minutes ago",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "apps",
        about: "Open a browser, mail draft, dialer or map",
        deps: &["os"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "audio",
        about: "One player for longer sound that goes on when the app is left",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "background",
        about: "Scheduled and timed jobs that run while the app is closed",
        deps: &[],
        extras: &[],
        notes: &["Needs an Application class implementing Home (see docs/native.md)"],
    },
    Spec {
        name: "battery",
        about: "Battery level, charging and power saving",
        deps: &["os"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "camera",
        about: "Live camera preview, QR/barcode scanning, torch and photos",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "clipboard",
        about: "Copy text and paste it on a tap",
        deps: &["os"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "counts",
        about: "Counts phones, starts, bugs, crashes and undone releases",
        deps: &[],
        extras: &[],
        notes: &["Sends to the release server named in release/settings"],
    },
    Spec {
        name: "design",
        about: "Ready-made pages, sections, rows and Calm theme",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "downloads",
        about: "Background file downloads that survive restarts",
        deps: &[],
        extras: &[],
        notes: &["Needs an Application class implementing Home (see docs/native.md)"],
    },
    Spec {
        name: "edit",
        about: "Edit a draft copy of a record and detect clashes",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "feel",
        about: "Touch feedback for a choice, a success or an error",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "flow",
        about: "Limit calls, try them again, and spare a broken server",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "form",
        about: "Generated forms with validation and saved drafts",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "frames",
        about: "Measure frame timings and late frames on the phone",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "html",
        about: "Parse HTML pages, tables and form fields in pure Drip",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "http",
        about: "HTTPS requests, cookies, forms, uploads and redirects",
        deps: &["lines", "pictures"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "json",
        about: "Decode and encode JSON for any Drip type",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "lines",
        about: "Server-sent event streams over HTTPS (uses http_android)",
        deps: &["http"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "links",
        about: "Typed deep links to screens with account scoping",
        deps: &[],
        extras: &[],
        notes: &[
            "Needs an Application class implementing Home (see docs/native.md)",
            "For web links, add WebLinks to AndroidManifest.xml and /.well-known/assetlinks.json",
        ],
    },
    Spec {
        name: "network",
        about: "Internet access and whether it may cost money",
        deps: &["os"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "notices",
        about: "Notifications with channels, buttons and lock-screen privacy",
        deps: &["os"],
        extras: &[],
        notes: &["Needs an Application class implementing Home (see docs/native.md)"],
    },
    Spec {
        name: "os",
        about: "Android itself from Drip, as far as the app allows it",
        deps: &[],
        extras: &[],
        notes: &[
            "Each file says what it uses, as in `needs Os(\"android.content.Intent\")` (see docs/os.md)",
        ],
    },
    Spec {
        name: "outbox",
        about: "Reliable calls queued in saved state and sent by a job",
        deps: &["background"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "pdf",
        about: "Write multi-page PDF documents from pictures",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "pick",
        about: "Choose photos or a file with the system picker",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "pictures",
        about: "Cached remote images and base64 pictures (uses http_android)",
        deps: &["http"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "place",
        about: "Coarse phone location and town name",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "sensors",
        about: "Foreground light, proximity, pressure, motion and step sensors",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "share",
        about: "Share text and files with other apps, and receive what they share",
        deps: &[],
        extras: &[],
        notes: &[
            "To receive shares, set settings share { types: \"text/plain, image/*\" } in app.drip, and use an Application class implementing Home (see docs/native.md)",
        ],
    },
    Spec {
        name: "sockets",
        about: "Bidirectional text and binary web sockets over TLS (wss://)",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "sounds",
        about: "Short sound cues bundled with the app",
        deps: &[],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "switches",
        about: "Remote feature switches changed without a release",
        deps: &[],
        extras: &[],
        notes: &["Fetches from the release server named in release/settings"],
    },
    Spec {
        name: "table",
        about: "SQLite tables for large record lists, with test stand-in",
        deps: &["json"],
        extras: &["table_pretend.drip"],
        notes: &["Includes table_pretend.drip for tests"],
    },
    Spec {
        name: "unlock",
        about: "Ask Android to confirm the screen lock or a biometric",
        deps: &["os"],
        extras: &[],
        notes: &[],
    },
    Spec {
        name: "web",
        about: "Websites in the app, with their look, scripts, cookies and messages",
        deps: &["os"],
        extras: &["webkit.drip"],
        notes: &[],
    },
    Spec {
        name: "widgets",
        about: "Widgets on the home screen, drawn from ordinary views",
        deps: &[],
        extras: &[],
        notes: &[
            "Needs an Application class implementing Home (see docs/native.md)",
            "The build has to compile out/native/res with aapt2",
        ],
    },
];

/// Historical renames: `(old_name, new_name)`. Empty today; kept in `Catalog` so renames are handled cleanly.
const RENAMED: &[(&str, &str)] = &[];

#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub name: String,
    pub about: String,
    pub deps: Vec<String>,
    pub notes: Vec<String>,
    /// Files owned by this plugin, keyed by path relative to `plugins/` (using `/`).
    pub files: BTreeMap<String, Vec<u8>>,
    /// Repository this plugin came from, or `None` for Drip's own built-in plugins.
    pub from: Option<Source>,
}

impl PluginInfo {
    /// Top-level entries under `plugins/` owned by this plugin (e.g. `http.drip`, `http_android`, `table_pretend.drip`).
    pub fn top_entries(&self) -> BTreeSet<String> {
        self.files
            .keys()
            .map(|rel| rel.split('/').next().unwrap_or(rel).to_string())
            .collect()
    }

    /// Drip module names provided by this plugin (used to check collisions with app files).
    pub fn module_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for entry in self.top_entries() {
            if let Some(stem) = entry.strip_suffix(".drip") {
                names.insert(stem.to_string());
            } else if self.files.contains_key(&format!("{entry}/{entry}.drip")) {
                names.insert(entry);
            }
        }
        names
    }

    pub fn has_native(&self) -> bool {
        self.files.keys().any(|rel| is_native_path(rel))
    }

    pub fn file_hashes(&self) -> BTreeMap<String, String> {
        self.files
            .iter()
            .map(|(rel, bytes)| (rel.clone(), sha256_hex(bytes)))
            .collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub plugins: BTreeMap<String, PluginInfo>,
    /// Map from companion top-level name (e.g. `http_android`, `table_pretend`) -> parent plugin name (`http`, `table`).
    pub companions: BTreeMap<String, String>,
    /// Map from historical name -> new plugin name.
    pub renamed: BTreeMap<String, String>,
    /// Repository `(address, wanted)` pairs that were fetched into this catalog.
    pub fetched_sources: BTreeSet<(String, Option<String>)>,
}

impl Catalog {
    pub fn builtin() -> Self {
        let mut plugins = BTreeMap::new();
        let mut companions = BTreeMap::new();
        for spec in SPECS {
            let own_file = format!("{}.drip", spec.name);
            let own_dir = format!("{}/", spec.name);
            let android_dir = format!("{}_android/", spec.name);
            let mut files = BTreeMap::new();
            for &(rel, bytes) in EMBEDDED {
                let owned = rel == own_file
                    || rel.starts_with(&own_dir)
                    || rel.starts_with(&android_dir)
                    || spec
                        .extras
                        .iter()
                        .any(|ex| rel == *ex || rel.starts_with(&format!("{ex}/")));
                if owned {
                    files.insert(rel.to_string(), bytes.to_vec());
                }
            }
            let info = PluginInfo {
                name: spec.name.to_string(),
                about: spec.about.to_string(),
                deps: spec.deps.iter().map(|s| (*s).to_string()).collect(),
                notes: spec.notes.iter().map(|s| (*s).to_string()).collect(),
                files,
                from: None,
            };
            for entry in info.top_entries() {
                let stem = entry.strip_suffix(".drip").unwrap_or(&entry);
                if stem != spec.name {
                    companions.insert(stem.to_string(), spec.name.to_string());
                }
            }
            plugins.insert(spec.name.to_string(), info);
        }
        let renamed = RENAMED
            .iter()
            .map(|(old, new)| ((*old).to_string(), (*new).to_string()))
            .collect();
        Self {
            plugins,
            companions,
            renamed,
            fetched_sources: BTreeSet::new(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&PluginInfo> {
        self.plugins.get(name)
    }

    /// Resolves `names` plus all transitive dependencies in deterministic order.
    pub fn resolve_closure(&self, names: &[String]) -> Result<Vec<&PluginInfo>, String> {
        let mut requested = Vec::new();
        for name in names {
            validate_name(name)?;
            if !self.plugins.contains_key(name) {
                if let Some(parent) = self.companions.get(name) {
                    return Err(format!(
                        "`{name}` is part of `{parent}`\n  Fix: run `drip plugin add {parent}`"
                    ));
                }
                if let Some(new_name) = self.renamed.get(name) {
                    return Err(format!(
                        "Plugin `{name}` was renamed to `{new_name}`\n  Fix: run `drip plugin add {new_name}`"
                    ));
                }
                let known = self.plugins.keys().map(String::as_str);
                let fix = match drip_compiler::closest(name, known) {
                    Some(close) => format!("\n  Fix: did you mean `{close}`?"),
                    None => "\n  Fix: run `drip plugin` to list available plugins".into(),
                };
                return Err(format!("There is no plugin called `{name}`{fix}"));
            }
            if !requested.contains(name) {
                requested.push(name.clone());
            }
        }
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        let mut stack: Vec<String> = requested.into_iter().rev().collect();
        while let Some(name) = stack.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let info = self.plugins.get(&name).expect("verified in catalog");
            order.push(info);
            for dep in info.deps.iter().rev() {
                if !seen.contains(dep) {
                    stack.push(dep.clone());
                }
            }
        }
        Ok(order)
    }

    /// Owner plugin for a top-level entry in `plugins/` (e.g. `http.drip` -> `http`, `http_android` -> `http`).
    pub fn owner_of_entry(&self, entry_name: &str) -> Option<&str> {
        let stem = entry_name.strip_suffix(".drip").unwrap_or(entry_name);
        if let Some((k, _)) = self.plugins.get_key_value(stem) {
            return Some(k.as_str());
        }
        self.companions.get(stem).map(String::as_str)
    }
}

/// Whether a path relative to `plugins/` belongs to native Android/Rust code or its metadata.
pub fn is_native_path(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or(rel);
    first.ends_with("_android")
        || rel.contains("/native/")
        || rel.ends_with("/plugin.drip")
        || rel.ends_with("/AndroidManifest.xml")
        || rel.ends_with(".kt")
        || rel.ends_with(".java")
        || rel.ends_with(".rs")
        || rel.ends_with("/Cargo.toml")
}

/// Requirements that an app has to satisfy after adding a plugin.
#[derive(Default, Debug)]
pub struct Requirements {
    /// Effects taking a `host: text`, e.g. `"Http"`, `"Downloads"`.
    pub hosts: Vec<String>,
    /// Fixed addresses named in `needs ..("host")` inside the plugin's `.drip` files.
    pub fixed_addresses: BTreeSet<String>,
    /// Setting names declared in `pub settings { ... }`.
    pub settings: Vec<String>,
    /// Permissions from `plugin.drip` that belong in the app's own `AndroidManifest.xml`.
    pub own_permissions: Vec<PermReq>,
    /// Permissions and components already in `native/AndroidManifest.xml` (merged by `drip native`).
    pub manifest_merged: Vec<String>,
    /// Classes of Android that its files name for the plugin `os`, without those that are always there.
    pub android: BTreeSet<String>,
    /// Extra setup notes (e.g. Application : Home, release/settings, libraries).
    pub notes: Vec<String>,
    /// Whether the plugin has native code and thus needs a new APK.
    pub has_native: bool,
    /// Native code languages present, e.g. `"Kotlin"`, `"Rust"`.
    pub native_kinds: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct PermReq {
    pub xml_line: String,
    pub asks_user: bool,
    pub uses: Vec<String>,
}

/// What a newer version of a plugin needs that the version on disk did not.
#[derive(Default, Debug)]
pub struct RequirementsDiff {
    pub own_permissions: Vec<PermReq>,
    pub manifest_merged: BTreeSet<String>,
    pub fixed_addresses: BTreeSet<String>,
    pub hosts: Vec<String>,
    pub android: BTreeSet<String>,
    pub added_native: bool,
    pub native_kinds: BTreeSet<String>,
}

impl RequirementsDiff {
    pub fn is_empty(&self) -> bool {
        self.own_permissions.is_empty()
            && self.manifest_merged.is_empty()
            && self.fixed_addresses.is_empty()
            && self.hosts.is_empty()
            && self.android.is_empty()
            && !self.added_native
    }
}

pub fn requirements(plugin: &PluginInfo) -> Requirements {
    requirements_from_files(&plugin.name, &plugin.files, &plugin.notes)
}

pub fn requirements_from_files(
    name: &str,
    files: &BTreeMap<String, Vec<u8>>,
    notes: &[String],
) -> Requirements {
    let mut req = Requirements {
        has_native: files.keys().any(|rel| is_native_path(rel)),
        notes: notes.to_vec(),
        ..Requirements::default()
    };

    for rel in files.keys() {
        if rel.ends_with(".kt") || rel.ends_with(".java") {
            req.native_kinds.insert("Kotlin".into());
        }
        if rel.ends_with(".rs") || rel.ends_with("/Cargo.toml") {
            req.native_kinds.insert("Rust".into());
        }
    }

    // Inspect the plugin's Drip file for host-checked effects and `pub settings`.
    let main_drip = format!("{name}.drip");
    let dir_drip = format!("{name}/{name}.drip");
    if let Some(bytes) = files.get(&main_drip).or_else(|| files.get(&dir_drip))
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        let parsed = read_once(text);
        for item in &parsed.file.items {
            match &item.kind {
                ItemKind::Effect(effect) if item.public && !effect.inputs.is_empty() => {
                    req.hosts.push(effect.name.text.clone());
                }
                ItemKind::Settings(None, fields) if item.public => {
                    for f in fields {
                        req.settings.push(f.name.text.clone());
                    }
                }
                _ => {}
            }
        }
    }

    for (rel, bytes) in files {
        if rel.ends_with(".drip")
            && !rel.ends_with("/plugin.drip")
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            let (android, addresses) = needed(text);
            req.android.extend(android);
            req.fixed_addresses.extend(addresses);
        }
    }

    // Read native/AndroidManifest.xml (if any) to see what `drip native` merges automatically.
    let mut manifest = Manifest::default();
    for (rel, bytes) in files {
        if rel.ends_with("/native/AndroidManifest.xml")
            && let Ok(m) = Manifest::read_library(bytes)
        {
            for p in &m.permissions {
                req.manifest_merged.push(p.clone());
            }
            for part in &m.parts {
                req.manifest_merged.push(part.clone());
            }
            manifest.permissions.extend(m.permissions);
            manifest.parts.extend(m.parts);
        }
    }

    // Read plugin.drip (if any) for permissions the app's own manifest must declare.
    for (rel, bytes) in files {
        if rel.ends_with("/plugin.drip")
            && let Ok(text) = std::str::from_utf8(bytes)
            && let Ok(meta) = NativeMeta::read(text)
        {
            for perm in meta.permissions {
                add_permission(&mut req, &perm, &manifest);
            }
        }
    }

    req
}

pub fn requirements_diff(old: &Requirements, new: &Requirements) -> RequirementsDiff {
    let old_perms: BTreeSet<&str> = old
        .own_permissions
        .iter()
        .map(|p| p.xml_line.as_str())
        .collect();
    let old_merged: BTreeSet<&str> = old.manifest_merged.iter().map(String::as_str).collect();
    let old_hosts: BTreeSet<&str> = old.hosts.iter().map(String::as_str).collect();

    let own_permissions = new
        .own_permissions
        .iter()
        .filter(|p| !old_perms.contains(p.xml_line.as_str()))
        .cloned()
        .collect();
    let manifest_merged = new
        .manifest_merged
        .iter()
        .filter(|m| !old_merged.contains(m.as_str()))
        .cloned()
        .collect();
    let fixed_addresses = new
        .fixed_addresses
        .difference(&old.fixed_addresses)
        .cloned()
        .collect();
    let hosts = new
        .hosts
        .iter()
        .filter(|h| !old_hosts.contains(h.as_str()))
        .cloned()
        .collect();
    let android = new.android.difference(&old.android).cloned().collect();
    let added_native = !old.has_native && new.has_native;
    let native_kinds = if added_native {
        new.native_kinds.clone()
    } else {
        BTreeSet::new()
    };

    RequirementsDiff {
        own_permissions,
        manifest_merged,
        fixed_addresses,
        hosts,
        android,
        added_native,
        native_kinds,
    }
}

/// The parts of Android and the addresses that a file needs.
fn needed(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut android, mut out) = (BTreeSet::new(), BTreeSet::new());
    let parsed = read_once(text);
    for item in &parsed.file.items {
        let ItemKind::Needs(expr) = &item.kind else {
            continue;
        };
        if let ExprKind::Call { of, inputs, .. } = &expr.kind {
            let effect = text[of.span.start..of.span.end].trim();
            for arg in inputs {
                if let (true, Some(part)) = (effect == "Os", text_literal(&arg.value)) {
                    android.insert(part);
                } else if let Some(host) = text_literal(&arg.value) {
                    out.insert(format!("{effect}(\"{host}\")"));
                } else {
                    let raw = text[arg.value.span.start..arg.value.span.end].trim();
                    out.insert(format!("{effect}({raw})"));
                }
            }
        }
    }
    (android, out)
}

fn text_literal(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Paren(inner) => text_literal(inner),
        ExprKind::Text(pieces) => {
            let mut s = String::new();
            for piece in pieces {
                match piece {
                    Piece::Text(t) => s.push_str(t),
                    Piece::Value(_) => return None,
                }
            }
            Some(s)
        }
        _ => None,
    }
}

/// What `os` lets every script use.
pub fn always() -> Vec<String> {
    let os = EMBEDDED.iter().find(|it| it.0 == "os/plugin.drip");
    let os = os.and_then(|it| std::str::from_utf8(it.1).ok());
    let os = os.and_then(|it| NativeMeta::read(it).ok()?.names);
    os.map(|it| it.always).unwrap_or_default()
}

fn add_permission(req: &mut Requirements, perm: &Permission, merged: &Manifest) {
    let listed = perm.listed();
    if merged.has(&listed) {
        return;
    }
    req.own_permissions.push(PermReq {
        xml_line: line_for(&listed),
        asks_user: asks_user(&perm.name),
        uses: perm.uses.clone(),
    });
}

/// Whether applying a change to `rel` touches native code or changes a `.drip` effect / native view interface.
pub fn file_changes_native(rel: &str, old_disk: Option<&[u8]>, new_bytes: Option<&[u8]>) -> bool {
    if is_native_path(rel) {
        return true;
    }
    if rel.ends_with(".drip") {
        return drip_interface_changed(old_disk.unwrap_or(&[]), new_bytes.unwrap_or(&[]));
    }
    false
}

/// Checks whether a `.drip` file changed its `pub effect` or `phone(...)` interface (which affects native code).
pub fn drip_interface_changed(old: &[u8], new: &[u8]) -> bool {
    let sig = |bytes: &[u8]| -> Vec<String> {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return vec![];
        };
        let parsed = read_once(text);
        let mut out = Vec::new();
        for item in &parsed.file.items {
            if let ItemKind::Effect(e) = &item.kind {
                let slice = &text[item.span.start..item.span.end];
                out.push(format!("effect:{}:{slice}", e.name.text));
            }
        }
        if text.contains("phone(") {
            out.push(format!("phone:{text}"));
        }
        out
    };
    sig(old) != sig(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_plugin_file_has_exactly_one_owner() {
        let catalog = Catalog::builtin();
        assert_eq!(catalog.plugins.len(), SPECS.len());
        let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
        for (name, info) in &catalog.plugins {
            assert!(!info.files.is_empty(), "{name} has no files");
            assert!(
                info.about.len() <= 68,
                "{name} description too long: {}",
                info.about
            );
            for rel in info.files.keys() {
                let prev = claimed.insert(rel.as_str(), name.as_str());
                assert!(
                    prev.is_none(),
                    "{rel} claimed by both {} and {name}",
                    prev.unwrap()
                );
            }
        }
        for &(rel, _) in EMBEDDED {
            assert!(
                claimed.contains_key(rel),
                "plugins/{rel} is not owned by any entry in SPECS"
            );
        }
    }

    #[test]
    fn declared_deps_cover_all_use_statements() {
        let catalog = Catalog::builtin();
        for (name, info) in &catalog.plugins {
            let closure: BTreeSet<String> = catalog
                .resolve_closure(std::slice::from_ref(name))
                .unwrap()
                .into_iter()
                .flat_map(|p| p.module_names())
                .collect();
            for (rel, bytes) in &info.files {
                if !rel.ends_with(".drip") || rel.ends_with("/plugin.drip") {
                    continue;
                }
                let text = std::str::from_utf8(bytes).unwrap();
                for item in &read_once(text).file.items {
                    if let ItemKind::Use(used) = &item.kind {
                        assert!(
                            closure.contains(&used.text),
                            "{rel} uses `{}` which is not in dependency closure of `{name}` ({closure:?})",
                            used.text
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn requirements_extracted_from_plugin_files() {
        let catalog = Catalog::builtin();
        let http = requirements(catalog.get("http").unwrap());
        assert_eq!(http.hosts, ["Http"]);
        assert!(http.has_native);
        assert!(
            http.own_permissions
                .iter()
                .any(|p| p.xml_line.contains("INTERNET"))
        );
        assert!(!http.settings.is_empty());

        let json = requirements(catalog.get("json").unwrap());
        assert!(!json.has_native);
        assert!(json.hosts.is_empty());
        assert!(json.own_permissions.is_empty());

        let place = requirements(catalog.get("place").unwrap());
        assert!(place.own_permissions.iter().any(|p| p.asks_user));
    }

    #[test]
    fn fixed_addresses_and_requirements_diff_are_detected() {
        let v1_files =
            BTreeMap::from([("charts.drip".into(), b"pub fn hi() -> int { 1 }\n".to_vec())]);
        let v2_files = BTreeMap::from([
            (
                "charts.drip".into(),
                b"needs Http(\"api.charts.example\")\nneeds Os(\"android.webkit.WebView\")\npub fn hi() -> int { 1 }\n".to_vec(),
            ),
            (
                "charts_android/plugin.drip".into(),
                b"android {\n  permission: \"android.permission.CAMERA\" for Charts\n}\n".to_vec(),
            ),
            (
                "charts_android/native/Charts.rs".into(),
                b"pub fn run() {}\n".to_vec(),
            ),
        ]);
        let old = requirements_from_files("charts", &v1_files, &[]);
        let new = requirements_from_files("charts", &v2_files, &[]);
        let diff = requirements_diff(&old, &new);
        assert!(!diff.is_empty());
        assert!(
            diff.fixed_addresses
                .contains("Http(\"api.charts.example\")")
        );
        assert!(diff.android.contains("android.webkit.WebView"));
        assert!(
            diff.own_permissions
                .iter()
                .any(|p| p.xml_line.contains("CAMERA"))
        );
        assert!(diff.added_native);
        assert!(diff.native_kinds.contains("Rust"));
    }
}
