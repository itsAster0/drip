//! Safely fetches plugins from another git repository without ever checking files out or running code from it.

use crate::plugin::catalog::{Catalog, PluginInfo};
use crate::plugin::record::Source;
use crate::plugin::safety::{validate_name, validate_rel_path};
use drip_compiler::read_once;
use drip_compiler::tree::ItemKind;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_FILES: usize = 2_000;
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A validated repository address and optional ref (`#tag`, `#branch`, or `#commit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressSpec {
    /// Canonical address (`https://...`, `ssh://...`, `git@host:path`, or an absolute local path).
    pub address: String,
    /// Optional ref asked for after `#`.
    pub wanted: Option<String>,
    /// True when the address points to a folder on this computer.
    pub is_local: bool,
}

/// Plugins loaded from a single commit of a repository.
#[derive(Clone, Debug)]
pub struct FetchedRepo {
    pub source: Source,
    pub plugins: BTreeMap<String, PluginInfo>,
    /// Companion top-level name (e.g. `charts_android`, `charts_pretend`) -> parent plugin name.
    pub companions: BTreeMap<String, String>,
    /// Unresolved `use` statements per plugin: `plugin_name -> Vec<(rel_path, module_name)>`.
    pub unresolved: BTreeMap<String, Vec<(String, String)>>,
    /// Built-in Drip plugins that also appeared under `plugins/` in the repository and were skipped.
    pub skipped_builtins: BTreeSet<String>,
}

impl FetchedRepo {
    /// Verifies that `selected` plugins and all of their transitive dependencies in this repository
    /// have no unresolved `use` references.
    pub fn check_unresolved(&self, selected: &[String]) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<String> = selected.to_vec();
        while let Some(name) = stack.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(missing) = self.unresolved.get(&name)
                && let Some((rel, module)) = missing.first()
            {
                return Err(format!(
                    "Plugin `{name}` (`plugins/{rel}`) uses `{module}`, which is neither in Drip nor in this repository"
                ));
            }
            if let Some(info) = self.plugins.get(&name) {
                for dep in &info.deps {
                    if self.plugins.contains_key(dep) && !seen.contains(dep) {
                        stack.push(dep.clone());
                    }
                }
            }
        }
        Ok(())
    }
}

/// Returns true if `arg` in `drip plugin add <arg> ...` should be parsed as a repository address
/// rather than a built-in Drip plugin name.
pub fn looks_like_address(arg: &str, builtin: &Catalog) -> bool {
    if arg.is_empty() {
        return false;
    }
    if arg.starts_with('-')
        || arg.contains("://")
        || arg.contains("::")
        || arg.contains('@')
        || arg.contains('#')
    {
        return true;
    }
    if !arg.contains('/')
        && (builtin.plugins.contains_key(arg)
            || builtin.companions.contains_key(arg)
            || builtin.renamed.contains_key(arg))
    {
        return false;
    }
    Path::new(arg).is_dir()
}

/// Returns true when `address` refers to a folder on this computer.
pub fn is_local_address(address: &str) -> bool {
    address.starts_with('/')
}

/// Returns true when `text` is a full 40-character lowercase hexadecimal git commit hash.
pub fn is_full_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_hex_40(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses and validates a user-supplied `<address>[#<ref>]`.
/// Local folders and `file:///` paths must exist on disk and are canonicalized to an absolute path.
pub fn parse_address(raw: &str) -> Result<AddressSpec, String> {
    parse_address_inner(raw, true)
}

/// Parses and validates a recorded `<address>[#<ref>]` from `drip.plugins`.
/// Absolute local paths do not need to exist on disk so offline commands work after deletion.
pub fn parse_recorded_source(raw: &str, commit: &str) -> Result<Source, String> {
    if !is_full_commit(commit) {
        return Err(format!(
            "`{commit}` is not a full 40-character lowercase git commit hash"
        ));
    }
    let spec = parse_address_inner(raw, false)?;
    Ok(Source {
        address: spec.address,
        wanted: spec.wanted,
        commit: commit.to_string(),
    })
}

fn parse_address_inner(raw: &str, require_local_exists: bool) -> Result<AddressSpec, String> {
    if raw.is_empty() {
        return Err("Repository address cannot be empty".into());
    }
    if raw.starts_with('-') {
        return Err("Repository address cannot start with `-`".into());
    }
    if has_whitespace_or_control(raw) {
        return Err("Repository address cannot contain whitespace or control characters".into());
    }

    let (addr_raw, ref_opt) = match raw.split_once('#') {
        Some((a, r)) => (a, Some(r)),
        None => (raw, None),
    };
    let wanted = match ref_opt {
        Some(r) => {
            validate_ref(r)?;
            if is_hex_40(r) {
                Some(r.to_ascii_lowercase())
            } else {
                Some(r.to_string())
            }
        }
        None => None,
    };

    let (address, is_local) = validate_and_normalize_address(addr_raw, require_local_exists)?;
    Ok(AddressSpec {
        address,
        wanted,
        is_local,
    })
}

fn has_whitespace_or_control(s: &str) -> bool {
    s.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Validates a git ref (`#branch`, `#tag`, or `#40-char-commit`). Never prints secrets.
pub fn validate_ref(r: &str) -> Result<(), String> {
    if r.is_empty() {
        return Err("Empty ref after `#` in repository address".into());
    }
    if r.starts_with('-') {
        return Err("Repository ref cannot start with `-`".into());
    }
    if has_whitespace_or_control(r) {
        return Err("Repository ref cannot contain whitespace or control characters".into());
    }
    if r.len() > 256 {
        return Err("Repository ref is too long".into());
    }
    if r == "@"
        || r.starts_with('/')
        || r.ends_with('/')
        || r.ends_with('.')
        || r.ends_with(".lock")
        || r.contains("..")
        || r.contains("@{")
        || r.contains("//")
        || r.bytes()
            .any(|b| matches!(b, b'\\' | b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'#'))
    {
        return Err(format!("`{r}` is not a valid git ref"));
    }
    if (7..40).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "Short commit `{r}` cannot be fetched by git\n  Fix: use the full 40-character commit hash, a tag, or a branch name"
        ));
    }
    Ok(())
}

fn validate_and_normalize_address(
    addr: &str,
    require_local_exists: bool,
) -> Result<(String, bool), String> {
    if addr.is_empty() {
        return Err("Repository address cannot be empty".into());
    }
    if addr.starts_with('-') {
        return Err("Repository address cannot start with `-`".into());
    }
    if has_whitespace_or_control(addr) {
        return Err("Repository address cannot contain whitespace or control characters".into());
    }
    if addr.contains("::") {
        return Err(
            "Git remote helpers (`ext::` and `::`) are not allowed\n  Fix: use `https://`, `ssh://`, `git@host:path`, or a local folder"
                .into(),
        );
    }

    if let Some((scheme, rest)) = addr.split_once("://") {
        let lower_scheme = scheme.to_ascii_lowercase();
        match lower_scheme.as_str() {
            "https" => {
                if scheme != "https" {
                    return Err("Use lowercase `https://` for the repository address".into());
                }
                if rest.contains('?') {
                    return Err(
                        "Refusing a repository address with a query string (it may contain a token)\n  Fix: remove `?…` from the address"
                            .into(),
                    );
                }
                let (authority, path) = rest.split_once('/').ok_or_else(|| {
                    "Repository address is missing a path after the host".to_string()
                })?;
                if authority.contains('@') {
                    return Err(
                        "Refusing a repository address with a username, password, or token in it (it would be written to drip.plugins)\n  Fix: remove the credentials from the address and let git authenticate separately"
                            .into(),
                    );
                }
                if authority.is_empty()
                    || authority.starts_with('-')
                    || authority.contains('\\')
                    || path.is_empty()
                    || path.contains('\\')
                {
                    return Err("Invalid `https://` repository address".into());
                }
                return Ok((addr.to_string(), false));
            }
            "ssh" => {
                if scheme != "ssh" {
                    return Err("Use lowercase `ssh://` for the repository address".into());
                }
                if rest.contains('?') {
                    return Err(
                        "Refusing a repository address with a query string\n  Fix: remove `?…` from the address"
                            .into(),
                    );
                }
                let (authority, path) = rest.split_once('/').ok_or_else(|| {
                    "Repository address is missing a path after the host".to_string()
                })?;
                let host = if let Some((userinfo, host)) = authority.rsplit_once('@') {
                    if userinfo.is_empty() || userinfo.contains('@') {
                        return Err("Invalid `ssh://` repository address".into());
                    }
                    if userinfo.contains(':') {
                        return Err(
                            "Refusing a repository address with a password or token in it (it would be written to drip.plugins)\n  Fix: remove the password from the address and use an SSH key"
                                .into(),
                        );
                    }
                    host
                } else {
                    authority
                };
                if host.is_empty()
                    || host.starts_with('-')
                    || host.contains('\\')
                    || path.is_empty()
                    || path.contains('\\')
                {
                    return Err("Invalid `ssh://` repository address".into());
                }
                return Ok((addr.to_string(), false));
            }
            "file" => {
                if scheme != "file" {
                    return Err("Use lowercase `file:///` for a local repository".into());
                }
                if !rest.starts_with('/') {
                    if rest.contains('@') {
                        return Err("Refusing a repository address with credentials in it".into());
                    }
                    return Err(
                        "Only local `file:///` paths are allowed\n  Fix: write `file:///path/to/repo` or pass the folder path directly"
                            .into(),
                    );
                }
                if rest.contains('?') {
                    return Err("Local repository path cannot contain `?`".into());
                }
                let local = normalize_local_path(rest, require_local_exists)?;
                return Ok((local, true));
            }
            "http" => {
                return Err(
                    "`http://` repository addresses are not allowed\n  Fix: use `https://` instead"
                        .into(),
                );
            }
            "git" => {
                return Err(
                    "`git://` repository addresses are not allowed\n  Fix: use `https://` or `ssh://` instead"
                        .into(),
                );
            }
            _ => {
                return Err(
                    "Unsupported repository address\n  Fix: use `https://`, `ssh://`, `git@host:path`, `file:///...`, or a local folder"
                        .into(),
                );
            }
        }
    }

    if addr.contains('@') {
        let Some((user, after_at)) = addr.split_once('@') else {
            unreachable!();
        };
        if user.contains(':') {
            return Err(
                "Refusing a repository address with a password or token in it (it would be written to drip.plugins)\n  Fix: use `git@host:path` without a password"
                    .into(),
            );
        }
        if user != "git" {
            return Err(
                "Refusing a repository address with a username or token before `@`\n  Fix: use `git@host:path` or `ssh://...`"
                    .into(),
            );
        }
        let Some((host, path)) = after_at.split_once(':') else {
            return Err(
                "Invalid SSH repository address\n  Fix: write it as `git@host:owner/repo`".into(),
            );
        };
        if host.is_empty()
            || host.starts_with('-')
            || host.contains('/')
            || host.contains('\\')
            || host.contains('@')
            || host.contains(':')
            || host.contains('?')
            || path.is_empty()
            || path.starts_with('-')
            || path.contains('\\')
            || path.contains('?')
        {
            return Err(
                "Invalid SSH repository address\n  Fix: write it as `git@host:owner/repo`".into(),
            );
        }
        return Ok((addr.to_string(), false));
    }

    let local = normalize_local_path(addr, require_local_exists)?;
    Ok((local, true))
}

fn normalize_local_path(path_str: &str, require_exists: bool) -> Result<String, String> {
    if path_str.contains('\\') || path_str.contains('#') || path_str.contains("::") {
        return Err("Invalid local repository path".into());
    }
    if require_exists {
        let path = Path::new(path_str);
        let meta = fs::metadata(path)
            .map_err(|e| format!("Cannot open local repository `{path_str}`: {e}"))?;
        if !meta.is_dir() {
            return Err(format!("`{path_str}` is not a folder"));
        }
        let canon = fs::canonicalize(path)
            .map_err(|e| format!("Cannot resolve local repository `{path_str}`: {e}"))?;
        let text = canon
            .to_str()
            .ok_or_else(|| "Local repository path is not valid UTF-8".to_string())?;
        if !text.starts_with('/')
            || text.starts_with('-')
            || has_whitespace_or_control(text)
            || text.contains('#')
            || text.contains("::")
        {
            return Err(
                "Resolved local repository path contains characters not allowed in drip.plugins"
                    .into(),
            );
        }
        Ok(text.to_string())
    } else {
        if !path_str.starts_with('/') {
            return Err(
                "Unsupported repository address\n  Fix: use `https://`, `ssh://`, `git@host:path`, or an absolute local path"
                    .into(),
            );
        }
        let path = Path::new(path_str);
        if path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(format!(
                "Recorded local repository path `{path_str}` must be canonical"
            ));
        }
        Ok(path_str.to_string())
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..100 {
            let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("drip-plugin-repo-{pid}-{seq}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        }
        Err("Could not create a temporary folder for git".into())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git_cmd(bare_dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.arg("-C").arg(bare_dir);
    cmd.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.https.allow=always",
        "-c",
        "protocol.ssh.allow=always",
        "-c",
        "protocol.file.allow=always",
        "-c",
        "http.followRedirects=initial",
    ]);
    cmd
}

/// Fetches a single commit from `spec` into a temporary bare repository (deleted on return)
/// and loads all non-Drip plugins from its `plugins/` folder.
pub fn fetch(spec: &AddressSpec, builtin: &Catalog) -> Result<FetchedRepo, String> {
    let tmp = TempDir::new()?;
    let init = Command::new("git")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "init",
            "--bare",
            "--quiet",
        ])
        .arg(&tmp.0)
        .output()
        .map_err(|e| format!("Could not run `git`: {e}"))?;
    if !init.status.success() {
        let stderr = String::from_utf8_lossy(&init.stderr);
        return Err(format!("`git init --bare` failed: {}", stderr.trim()));
    }

    let target_ref = spec.wanted.as_deref().unwrap_or("HEAD");
    let fetch_out = git_cmd(&tmp.0)
        .args([
            "fetch",
            "--depth",
            "1",
            "--no-tags",
            "--no-recurse-submodules",
            "--",
            &spec.address,
            target_ref,
        ])
        .output()
        .map_err(|e| format!("Could not run `git fetch`: {e}"))?;
    if !fetch_out.status.success() {
        let detail = first_error_line(&fetch_out.stderr);
        let msg = if detail.is_empty() {
            format!("Could not fetch `{}`", spec.address)
        } else {
            format!("Could not fetch `{}`: {detail}", spec.address)
        };
        return Err(format!(
            "{msg}\n  Fix: check the repository address, ref, and network access"
        ));
    }

    let rev = git_cmd(&tmp.0)
        .args(["rev-parse", "--verify", "FETCH_HEAD^{commit}"])
        .output()
        .map_err(|e| format!("Could not run `git rev-parse`: {e}"))?;
    if !rev.status.success() {
        let detail = first_error_line(&rev.stderr);
        return Err(format!("Could not resolve fetched commit: {detail}"));
    }
    let commit = String::from_utf8(rev.stdout)
        .map_err(|_| "git returned a non-UTF-8 commit hash".to_string())?
        .trim()
        .to_string();
    if !is_full_commit(&commit) {
        return Err(format!("git returned an unexpected commit hash `{commit}`"));
    }

    let tree_entries = read_plugins_tree(&tmp.0, &commit)?;
    let blobs = read_blobs_batch(&tmp.0, &tree_entries)?;
    let mut files = BTreeMap::new();
    for entry in tree_entries {
        let bytes = blobs
            .get(&entry.oid)
            .ok_or_else(|| format!("Missing blob for `plugins/{}`", entry.rel))?
            .clone();
        files.insert(entry.rel, bytes);
    }

    let source = Source {
        address: spec.address.clone(),
        wanted: spec.wanted.clone(),
        commit,
    };
    group_plugins(source, files, builtin)
}

fn first_error_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

#[derive(Debug)]
struct TreeEntry {
    rel: String,
    oid: String,
    size: u64,
}

fn read_plugins_tree(bare_dir: &Path, commit: &str) -> Result<Vec<TreeEntry>, String> {
    let out = git_cmd(bare_dir)
        .args(["ls-tree", "-r", "-z", "--long", commit, "--", "plugins"])
        .output()
        .map_err(|e| format!("Could not run `git ls-tree`: {e}"))?;
    if !out.status.success() {
        let detail = first_error_line(&out.stderr);
        return Err(format!("Could not list `plugins/` in repository: {detail}"));
    }
    parse_ls_tree(&out.stdout)
}

fn parse_ls_tree(raw: &[u8]) -> Result<Vec<TreeEntry>, String> {
    let mut entries = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut lower_seen: BTreeMap<String, String> = BTreeMap::new();

    for record in raw.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let tab = record
            .iter()
            .position(|&b| b == b'\t')
            .ok_or_else(|| "Unexpected output from `git ls-tree`".to_string())?;
        let meta = std::str::from_utf8(&record[..tab])
            .map_err(|_| "Non-UTF-8 metadata from `git ls-tree`".to_string())?;
        let path = std::str::from_utf8(&record[tab + 1..])
            .map_err(|_| "Repository contains a non-UTF-8 path under `plugins/`".to_string())?;

        let parts: Vec<&str> = meta.split_whitespace().collect();
        let [mode, kind, oid, size_str] = parts.as_slice() else {
            return Err(format!("Unexpected `git ls-tree` entry for {path:?}"));
        };

        match *mode {
            "100644" | "100755" => {}
            "120000" => {
                return Err(format!(
                    "Refusing symlink {path:?} in repository (only regular files are allowed)"
                ));
            }
            "160000" => {
                return Err(format!(
                    "Refusing submodule {path:?} in repository (only regular files are allowed)"
                ));
            }
            other => {
                return Err(format!(
                    "Refusing non-regular file {path:?} (mode {other}) in repository"
                ));
            }
        }
        if *kind != "blob" {
            return Err(format!(
                "Refusing {path:?} in repository (expected a regular file, found `{kind}`)"
            ));
        }

        if path == "plugins" {
            return Err("`plugins` in this repository is a file, not a folder".into());
        }
        let Some(rel) = path.strip_prefix("plugins/") else {
            continue;
        };
        validate_rel_path(rel)?;

        // Check case-insensitive collisions on both full paths and every ancestor folder prefix.
        let mut prefix = String::new();
        for (idx, seg) in rel.split('/').enumerate() {
            if idx > 0 {
                prefix.push('/');
            }
            prefix.push_str(seg);
            let low = prefix.to_ascii_lowercase();
            if let Some(prev) = lower_seen.get(&low) {
                if prev != &prefix {
                    return Err(format!(
                        "Repository has paths that differ only in upper and lower case: `plugins/{prev}` and `plugins/{prefix}`"
                    ));
                }
            } else {
                lower_seen.insert(low, prefix.clone());
            }
        }

        let size: u64 = size_str
            .parse()
            .map_err(|_| format!("Invalid size `{size_str}` for `plugins/{rel}`"))?;
        if entries.len() >= MAX_FILES {
            return Err(format!(
                "Repository has more than {MAX_FILES} files under `plugins/`"
            ));
        }
        if size > MAX_FILE_BYTES {
            return Err(format!(
                "File `plugins/{rel}` is larger than 8 MB ({size} bytes)"
            ));
        }
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > MAX_TOTAL_BYTES {
            return Err("Files under `plugins/` exceed the 64 MB limit".into());
        }

        entries.push(TreeEntry {
            rel: rel.to_string(),
            oid: (*oid).to_string(),
            size,
        });
    }

    if entries.is_empty() {
        return Err(
            "This repository has no `plugins/` folder (or it has no files)\n  Fix: a plugin repository puts its plugins in `plugins/`"
                .into(),
        );
    }

    Ok(entries)
}

fn read_blobs_batch(
    bare_dir: &Path,
    entries: &[TreeEntry],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut expected: BTreeMap<&str, u64> = BTreeMap::new();
    for e in entries {
        expected.insert(e.oid.as_str(), e.size);
    }

    let mut child = git_cmd(bare_dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run `git cat-file`: {e}"))?;

    // Git answers while it still reads. So with many files, both would wait for each other without a thread.
    let asked: String = expected.keys().map(|oid| format!("{oid}\n")).collect();
    let mut stdin = child.stdin.take().expect("it's piped");
    std::thread::spawn(move || stdin.write_all(asked.as_bytes()));

    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for `git cat-file`: {e}"))?;
    if !out.status.success() {
        let detail = first_error_line(&out.stderr);
        return Err(format!("`git cat-file --batch` failed: {detail}"));
    }

    let buf = out.stdout;
    let mut pos = 0;
    let mut total: u64 = 0;
    let mut result = BTreeMap::new();
    while pos < buf.len() {
        let Some(nl) = buf[pos..].iter().position(|&b| b == b'\n') else {
            return Err("Truncated header from `git cat-file --batch`".into());
        };
        let header = std::str::from_utf8(&buf[pos..pos + nl])
            .map_err(|_| "Invalid header from `git cat-file --batch`".to_string())?;
        pos += nl + 1;
        let parts: Vec<&str> = header.split_whitespace().collect();
        let [oid, kind, size_str] = parts.as_slice() else {
            return Err(format!("Unexpected `git cat-file` header: `{header}`"));
        };
        if *kind != "blob" {
            return Err(format!("Expected blob for `{oid}`, got `{kind}`"));
        }
        let size: usize = size_str
            .parse()
            .map_err(|_| format!("Invalid blob size `{size_str}`"))?;
        if size as u64 > MAX_FILE_BYTES {
            return Err(format!("Blob `{oid}` exceeds the 8 MB limit"));
        }
        total = total.saturating_add(size as u64);
        if total > MAX_TOTAL_BYTES {
            return Err("Repository blobs exceed the 64 MB limit".into());
        }
        if pos + size > buf.len() {
            return Err("Truncated blob body from `git cat-file --batch`".into());
        }
        if let Some(&want_size) = expected.get(oid)
            && want_size != size as u64
        {
            return Err(format!(
                "Blob `{oid}` size mismatch (expected {want_size}, got {size})"
            ));
        }
        result.insert((*oid).to_string(), buf[pos..pos + size].to_vec());
        pos += size;
        if pos < buf.len() && buf[pos] == b'\n' {
            pos += 1;
        }
    }
    Ok(result)
}

fn group_plugins(
    source: Source,
    files: BTreeMap<String, Vec<u8>>,
    builtin: &Catalog,
) -> Result<FetchedRepo, String> {
    let mut skipped_builtins = BTreeSet::new();
    // Separate top-level entries into top-level `.drip` files and top-level directories.
    let mut top_drip_files: BTreeSet<String> = BTreeSet::new();
    let mut top_dirs: BTreeSet<String> = BTreeSet::new();
    let mut kept_files: Vec<(String, Vec<u8>)> = Vec::new();

    for (rel, bytes) in files {
        let top = rel.split('/').next().unwrap_or(&rel);
        if top == ".DS_Store" || rel.ends_with("/.DS_Store") {
            continue;
        }
        if let Some(builtin_owner) = builtin.owner_of_entry(top) {
            skipped_builtins.insert(builtin_owner.to_string());
            continue;
        }
        if rel.contains('/') {
            validate_name(top)?;
            top_dirs.insert(top.to_string());
        } else {
            let Some(stem) = top.strip_suffix(".drip") else {
                return Err(format!(
                    "`plugins/{rel}` is not a `.drip` file or plugin folder"
                ));
            };
            validate_name(stem)?;
            top_drip_files.insert(stem.to_string());
        }
        kept_files.push((rel, bytes));
    }

    // Identify primary plugin names: `<name>.drip` or `<name>/`, excluding companions whose base plugin exists here.
    let mut primary_names: BTreeSet<String> = BTreeSet::new();
    let has_base = |base: &str| top_drip_files.contains(base) || top_dirs.contains(base);

    for stem in &top_drip_files {
        if let Some(base) = stem.strip_suffix("_pretend")
            && has_base(base)
        {
            continue;
        }
        primary_names.insert(stem.clone());
    }
    for dir in &top_dirs {
        if let Some(base) = dir.strip_suffix("_android")
            && has_base(base)
        {
            continue;
        }
        primary_names.insert(dir.clone());
    }

    if primary_names.is_empty() {
        return Err(
            "This repository has no plugins of its own under `plugins/`\n  Fix: put plugins in `plugins/<name>.drip` or `plugins/<name>/`"
                .into(),
        );
    }

    // Assign every file to its owning primary plugin and build companion map.
    let mut by_plugin: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    let mut companions: BTreeMap<String, String> = BTreeMap::new();
    for name in &primary_names {
        by_plugin.insert(name.clone(), BTreeMap::new());
    }

    for (rel, bytes) in kept_files {
        let top = rel.split('/').next().unwrap_or(&rel);
        let owner = if rel.contains('/') {
            if let Some(base) = top.strip_suffix("_android")
                && primary_names.contains(base)
            {
                companions.insert(top.to_string(), base.to_string());
                base.to_string()
            } else {
                top.to_string()
            }
        } else {
            let stem = top.strip_suffix(".drip").expect("checked above");
            if let Some(base) = stem.strip_suffix("_pretend")
                && primary_names.contains(base)
            {
                companions.insert(stem.to_string(), base.to_string());
                base.to_string()
            } else {
                stem.to_string()
            }
        };
        by_plugin
            .get_mut(&owner)
            .expect("owner is primary")
            .insert(rel, bytes);
    }

    // Verify each primary plugin actually has a main `.drip` file (`<name>.drip` or `<name>/<name>.drip`).
    for (name, pfiles) in &by_plugin {
        let single = format!("{name}.drip");
        let folder = format!("{name}/{name}.drip");
        if !pfiles.contains_key(&single) && !pfiles.contains_key(&folder) {
            return Err(format!(
                "Folder `plugins/{name}/` has no `plugins/{folder}` file"
            ));
        }
    }

    // Build initial PluginInfo entries and map every module name provided by this repository to its owning plugin.
    let mut plugins: BTreeMap<String, PluginInfo> = BTreeMap::new();
    let mut repo_modules: BTreeMap<String, String> = BTreeMap::new();
    for (name, pfiles) in by_plugin {
        let about = first_doc_line(&name, &pfiles);
        let info = PluginInfo {
            name: name.clone(),
            about,
            deps: Vec::new(),
            notes: Vec::new(),
            files: pfiles,
            from: Some(source.clone()),
        };
        for module in info.module_names() {
            repo_modules.insert(module, name.clone());
        }
        plugins.insert(name, info);
    }

    // Discover dependencies from `use` / `use x.of(...)` in each plugin's `.drip` files using the compiler parser.
    let mut unresolved: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (name, info) in &mut plugins {
        let own_modules = info.module_names();
        let mut deps: BTreeSet<String> = BTreeSet::new();
        for (rel, bytes) in &info.files {
            if !rel.ends_with(".drip") || rel.ends_with("/plugin.drip") {
                continue;
            }
            let text = std::str::from_utf8(bytes)
                .map_err(|_| format!("`plugins/{rel}` is not valid UTF-8"))?;
            let parsed = read_once(text);
            for item in &parsed.file.items {
                let used = match &item.kind {
                    ItemKind::Use(n) => Some(n.text.as_str()),
                    ItemKind::UseMade(m) => Some(m.file.text.as_str()),
                    _ => None,
                };
                let Some(mod_name) = used else {
                    continue;
                };
                if own_modules.contains(mod_name) {
                    continue;
                }
                if let Some(repo_owner) = repo_modules.get(mod_name) {
                    if repo_owner != name {
                        deps.insert(repo_owner.clone());
                    }
                } else if let Some(drip_owner) = builtin.owner_of_entry(mod_name) {
                    deps.insert(drip_owner.to_string());
                } else {
                    unresolved
                        .entry(name.clone())
                        .or_default()
                        .push((rel.clone(), mod_name.to_string()));
                }
            }
        }
        info.deps = deps.into_iter().collect();
    }

    Ok(FetchedRepo {
        source,
        plugins,
        companions,
        unresolved,
        skipped_builtins,
    })
}

fn first_doc_line(name: &str, files: &BTreeMap<String, Vec<u8>>) -> String {
    let main_drip = format!("{name}.drip");
    let dir_drip = format!("{name}/{name}.drip");
    let Some(bytes) = files.get(&main_drip).or_else(|| files.get(&dir_drip)) else {
        return String::new();
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return String::new();
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(doc) = trimmed.strip_prefix("///") {
            let doc = doc.trim();
            if !doc.is_empty() {
                return doc.to_string();
            }
        } else if !trimmed.is_empty() && !trimmed.starts_with("//") {
            break;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_addresses_and_refs() {
        let https = parse_address("https://github.com/somebody/charts").unwrap();
        assert_eq!(https.address, "https://github.com/somebody/charts");
        assert_eq!(https.wanted, None);
        assert!(!https.is_local);

        let with_tag = parse_address("https://github.com/somebody/charts#v1.2.0").unwrap();
        assert_eq!(with_tag.wanted.as_deref(), Some("v1.2.0"));

        let commit = "0123456789abcdef0123456789abcdef01234567";
        let with_commit =
            parse_address(&format!("https://github.com/somebody/charts#{commit}")).unwrap();
        assert_eq!(with_commit.wanted.as_deref(), Some(commit));

        let ssh = parse_address("ssh://git@github.com/somebody/charts#main").unwrap();
        assert_eq!(ssh.address, "ssh://git@github.com/somebody/charts");
        assert_eq!(ssh.wanted.as_deref(), Some("main"));
        assert!(!ssh.is_local);

        let scp = parse_address("git@github.com:somebody/charts.git#release/1").unwrap();
        assert_eq!(scp.address, "git@github.com:somebody/charts.git");
        assert_eq!(scp.wanted.as_deref(), Some("release/1"));
        assert!(!scp.is_local);
    }

    #[test]
    fn refuses_unsafe_addresses_without_printing_secrets() {
        let secret = "ghp_SUPERSECRETTOKEN999";
        let cases = [
            "http://github.com/somebody/charts",
            "HTTP://github.com/somebody/charts",
            "git://github.com/somebody/charts",
            "ext::sh -c echo",
            "EXT::echo",
            "-https://github.com/somebody/charts",
            "--upload-pack=evil",
            "https://github.com/somebody/charts ",
            "https://github.com/somebody/charts\n",
            "https://github.com/somebody/charts\t",
            "https://github.com/somebody/charts\x00",
            "https://github.com/somebody/charts#bad ref",
            "https://github.com/somebody/charts#-flag",
            "https://github.com/somebody/charts#a..b",
            "https://github.com/somebody/charts#HEAD@{0}",
            "https://github.com/somebody/charts#abc1234",
            "https://github.com/somebody/charts#",
            "ftp://example.com/repo",
            "file://otherhost/tmp/repo",
        ];
        for bad in cases {
            assert!(parse_address(bad).is_err(), "should refuse: {bad:?}");
        }

        let secret_cases = [
            format!("https://{secret}@github.com/somebody/charts"),
            format!("https://user:{secret}@github.com/somebody/charts"),
            format!("https://github.com/somebody/charts?token={secret}"),
            format!("ssh://git:{secret}@github.com/somebody/charts"),
            format!("user:{secret}@github.com:somebody/charts"),
            format!("{secret}@github.com:somebody/charts"),
            format!("file://user:{secret}@/tmp/charts"),
        ];
        for bad in secret_cases {
            let err = parse_address(&bad).unwrap_err();
            assert!(
                !err.contains(secret),
                "secret leaked in error for {bad}: {err}"
            );
        }

        let short = parse_address("https://github.com/somebody/charts#4aeb90ae").unwrap_err();
        assert!(short.contains("Short commit"), "{short}");
    }

    #[test]
    fn ls_tree_rejects_symlinks_submodules_case_clashes_and_limits() {
        let oid = "0".repeat(40);
        // Symlink
        let sym = format!("120000 blob {oid}      5\tplugins/link.drip\0");
        let err = parse_ls_tree(sym.as_bytes()).unwrap_err();
        assert!(
            err.contains("symlink") && err.contains("plugins/link.drip"),
            "{err}"
        );

        // Submodule
        let sub = format!("160000 commit {oid}      -\tplugins/sub\0");
        let err = parse_ls_tree(sub.as_bytes()).unwrap_err();
        assert!(
            err.contains("submodule") && err.contains("plugins/sub"),
            "{err}"
        );

        // Case-insensitive collision
        let clash = format!(
            "100644 blob {oid}      5\tplugins/a/File.kt\0100644 blob {oid}      5\tplugins/a/file.kt\0"
        );
        let err = parse_ls_tree(clash.as_bytes()).unwrap_err();
        assert!(err.contains("upper and lower case"), "{err}");

        // Folder case collision
        let dir_clash = format!(
            "100644 blob {oid}      5\tplugins/Charts/a.drip\0100644 blob {oid}      5\tplugins/charts/b.drip\0"
        );
        let err = parse_ls_tree(dir_clash.as_bytes()).unwrap_err();
        assert!(err.contains("upper and lower case"), "{err}");

        // Single file > 8 MB
        let big = format!(
            "100644 blob {oid} {}\tplugins/big.drip\0",
            MAX_FILE_BYTES + 1
        );
        let err = parse_ls_tree(big.as_bytes()).unwrap_err();
        assert!(err.contains("8 MB"), "{err}");

        // Total > 64 MB (9 files of 8 MB each = 72 MB)
        let mut total_buf = Vec::new();
        for i in 0..9 {
            total_buf.extend_from_slice(
                format!("100644 blob {oid} {MAX_FILE_BYTES}\tplugins/p/f{i}.bin\0").as_bytes(),
            );
        }
        let err = parse_ls_tree(&total_buf).unwrap_err();
        assert!(err.contains("64 MB"), "{err}");

        // More than 2,000 files
        let mut many_buf = Vec::new();
        for i in 0..=MAX_FILES {
            many_buf
                .extend_from_slice(format!("100644 blob {oid} 1\tplugins/p/f{i}.txt\0").as_bytes());
        }
        let err = parse_ls_tree(&many_buf).unwrap_err();
        assert!(err.contains("2000") || err.contains("2,000"), "{err}");
    }
}
