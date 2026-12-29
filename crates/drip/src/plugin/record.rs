//! Reads and writes `drip.plugins` at the root of an app. Plain, sorted UTF-8 text so git diffs stay small and readable.

use crate::plugin::repository::{is_full_commit, is_local_address, parse_recorded_source};
use crate::plugin::safety::{validate_name, validate_rel_path};
use drip_engine::release::sha256;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Name of the committed tracking file at the app root.
pub const FILE: &str = "drip.plugins";

const HEADER: &str = "# Written by `drip plugin`. Commit this file with the app.\nversion 1\n";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub plugins: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Repository address (`https://...`, `ssh://...`, `git@host:path`, or an absolute local path).
    pub address: String,
    /// Optional ref (`#tag`, `#branch`, or `#commit`) recorded for `sync`.
    pub wanted: Option<String>,
    /// Resolved 40-character lowercase hexadecimal git commit hash.
    pub commit: String,
}

impl Source {
    pub fn is_local(&self) -> bool {
        is_local_address(&self.address)
    }

    pub fn format_spec(&self) -> String {
        match &self.wanted {
            Some(r) => format!("{}#{r}", self.address),
            None => self.address.clone(),
        }
    }

    /// True when the recorded ref is itself a full 40-character commit hash, which never moves.
    pub fn is_pinned_commit(&self) -> bool {
        self.wanted.as_deref().is_some_and(is_full_commit)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// 40-char git commit of Drip (or `"unknown"` when built without git), or the repository's 40-char commit.
    pub commit: String,
    /// Origin repository for plugins not shipped by Drip itself.
    pub source: Option<Source>,
    /// Relative path under `plugins/` -> lowercase 64-char SHA-256 hex.
    pub files: BTreeMap<String, String>,
}

impl Record {
    /// Reads `<project>/drip.plugins`, returning `Ok(None)` when absent. Refuses symlinks and invalid paths.
    pub fn read(project: &Path) -> Result<Option<Self>, String> {
        let path = project.join(FILE);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!("{}: refusing to follow a symlink", path.display()));
                }
                if !meta.is_file() {
                    return Err(format!("{}: expected a regular file", path.display()));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text)
            .map(Some)
            .map_err(|why| format!("{}: {why}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut seen_version = false;
        let mut plugins: BTreeMap<String, Entry> = BTreeMap::new();
        let mut current: Option<String> = None;
        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if !seen_version {
                if trimmed == "version 1" {
                    seen_version = true;
                    continue;
                }
                return Err(format!(
                    "line {line_no}: expected `version 1`, found `{trimmed}`"
                ));
            }
            if raw.starts_with(' ') || raw.starts_with('\t') {
                let Some(plugin) = current.as_deref() else {
                    return Err(format!(
                        "line {line_no}: file entry appears before any `plugin` header"
                    ));
                };
                let (rel, hash) = trimmed
                    .rsplit_once(' ')
                    .ok_or_else(|| format!("line {line_no}: expected `<path> <sha256>`"))?;
                let rel = rel.trim();
                validate_rel_path(rel).map_err(|why| format!("line {line_no}: {why}"))?;
                if !is_sha256(hash) {
                    return Err(format!(
                        "line {line_no}: `{hash}` is not a 64-character lowercase SHA-256 hash"
                    ));
                }
                let entry = plugins.get_mut(plugin).expect("current plugin exists");
                if entry
                    .files
                    .insert(rel.to_string(), hash.to_string())
                    .is_some()
                {
                    return Err(format!(
                        "line {line_no}: duplicate file `{rel}` in plugin `{plugin}`"
                    ));
                }
            } else {
                let parts: Vec<&str> = trimmed.split_whitespace().collect();
                let (name, commit, source) = match parts.as_slice() {
                    ["plugin", name, commit] => {
                        if !is_commit(commit) {
                            return Err(format!(
                                "line {line_no}: `{commit}` is not a git commit or `unknown`"
                            ));
                        }
                        (*name, *commit, None)
                    }
                    ["plugin", name, commit, from] => {
                        let source = parse_recorded_source(from, commit)
                            .map_err(|why| format!("line {line_no}: {why}"))?;
                        (*name, *commit, Some(source))
                    }
                    _ => {
                        return Err(format!(
                            "line {line_no}: expected `plugin <name> <commit>` or `plugin <name> <commit> <address>`"
                        ));
                    }
                };
                validate_name(name).map_err(|why| format!("line {line_no}: {why}"))?;
                if plugins.contains_key(name) {
                    return Err(format!("line {line_no}: duplicate plugin `{name}`"));
                }
                plugins.insert(
                    name.to_string(),
                    Entry {
                        commit: commit.to_string(),
                        source,
                        files: BTreeMap::new(),
                    },
                );
                current = Some(name.to_string());
            }
        }
        if !seen_version {
            return Err("missing `version 1` header".into());
        }
        Ok(Self { plugins })
    }

    pub fn encode(&self) -> String {
        let mut out = String::from(HEADER);
        for (name, entry) in &self.plugins {
            out.push('\n');
            match &entry.source {
                Some(src) => {
                    out.push_str(&format!(
                        "plugin {name} {} {}\n",
                        entry.commit,
                        src.format_spec()
                    ));
                }
                None => {
                    out.push_str(&format!("plugin {name} {}\n", entry.commit));
                }
            }
            for (rel, hash) in &entry.files {
                out.push_str(&format!("  {rel} {hash}\n"));
            }
        }
        out
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    sha256(bytes).to_string()
}

pub fn current_commit() -> &'static str {
    if crate::older::COMMIT.is_empty() {
        "unknown"
    } else {
        crate::older::COMMIT
    }
}

pub fn short_commit(commit: &str) -> &str {
    if commit == "unknown" {
        return "unknown";
    }
    &commit[..commit.len().min(8)]
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_commit(text: &str) -> bool {
    text == "unknown"
        || ((7..=64).contains(&text.len())
            && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_rejects_bad_paths() {
        let mut record = Record::default();
        let hash = sha256_hex(b"hello");
        let commit = "4aeb90ae2b1c3d4e5f6a7b8c9d0e1f2a3b4c5d6e";
        record.plugins.insert(
            "json".into(),
            Entry {
                commit: commit.into(),
                source: None,
                files: BTreeMap::from([("json.drip".into(), hash.clone())]),
            },
        );
        record.plugins.insert(
            "charts".into(),
            Entry {
                commit: commit.into(),
                source: Some(Source {
                    address: "https://github.com/somebody/charts".into(),
                    wanted: Some("v1".into()),
                    commit: commit.into(),
                }),
                files: BTreeMap::from([("charts.drip".into(), hash.clone())]),
            },
        );
        let text = record.encode();
        assert!(text.contains(&format!(
            "plugin charts {commit} https://github.com/somebody/charts#v1\n"
        )));
        assert_eq!(Record::parse(&text).unwrap(), record);

        for bad in [
            "version 2\n",
            "version 1\n  a.drip 0000000000000000000000000000000000000000000000000000000000000000\n",
            &format!("version 1\nplugin http unknown\n  ../escape.drip {hash}\n"),
            &format!("version 1\nplugin http unknown\n  /etc/passwd {hash}\n"),
            &format!("version 1\nplugin ../bad unknown\n  a.drip {hash}\n"),
            "version 1\nplugin http unknown\n  a.drip notahash\n",
            &format!(
                "version 1\nplugin charts {commit} http://github.com/somebody/charts\n  charts.drip {hash}\n"
            ),
            &format!(
                "version 1\nplugin charts {commit} https://secret@github.com/somebody/charts\n  charts.drip {hash}\n"
            ),
            &format!(
                "version 1\nplugin charts unknown https://github.com/somebody/charts\n  charts.drip {hash}\n"
            ),
            &format!(
                "version 1\nplugin charts 4aeb90ae https://github.com/somebody/charts\n  charts.drip {hash}\n"
            ),
        ] {
            assert!(Record::parse(bad).is_err(), "{bad}");
        }
    }
}
