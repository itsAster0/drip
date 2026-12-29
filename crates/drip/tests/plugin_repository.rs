//! End-to-end tests for `drip plugin` with external git repositories (local temp repos, no network).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

fn temp_dir(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!(
        "drip-plugin-repo-test-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn drip_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_drip"));
    for k in ["NO_COLOR", "CLICOLOR_FORCE", "CLICOLOR"] {
        cmd.env_remove(k);
    }
    cmd.current_dir(dir).args(args);
    cmd
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out: Output = drip_cmd(dir, args).output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[track_caller]
fn good(dir: &Path, args: &[&str]) -> String {
    let (code, out, err) = run(dir, args);
    assert_eq!(code, 0, "{args:?} failed:\nstdout:\n{out}\nstderr:\n{err}");
    out
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "--quiet"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.com"]);
}

fn commit_all(dir: &Path, msg: &str) -> String {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "--quiet", "-m", msg]);
    git(dir, &["rev-parse", "HEAD"])
}

fn write_file(base: &Path, rel: &str, content: &str) {
    let path = base.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn add_all_and_one_with_deps_preview_confirm_offline_status_and_check() {
    let root = temp_dir("add-all-one");
    let repo = root.join("charts-repo");
    init_repo(&repo);

    // Repository has two plugins (`charts` depending on `helper` + Drip's `json`, plus `extra`),
    // AND a stale copy of Drip's own `json.drip` which MUST NOT be taken from the repo.
    write_file(
        &repo,
        "plugins/helper.drip",
        "/// Small math helpers\npub fn twice(n: int) -> int { n * 2 }\n",
    );
    write_file(
        &repo,
        "plugins/charts.drip",
        "/// Simple charts\nuse helper\nuse json\nuse http\nuse os\nneeds Http(\"api.charts.example\")\nneeds Os(\"android.webkit.WebView\")\n\npub effect ChartHost(host: text) {\n  send(url: text) -> text!\n}\n\npub fn bar(n: int) -> text {\n  Os.tell([os.make(\"android.webkit.WebView.reload()\")])\n  return json.encode(helper.twice(n))\n}\n",
    );
    write_file(
        &repo,
        "plugins/charts_android/charts_android.drip",
        "use charts\nanswer ChartHost\n",
    );
    write_file(
        &repo,
        "plugins/charts_android/plugin.drip",
        "android {\n  permission: \"android.permission.CAMERA\" for ChartHost\n}\n",
    );
    write_file(
        &repo,
        "plugins/charts_android/native/AndroidManifest.xml",
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n  <uses-permission android:name=\"android.permission.VIBRATE\" />\n</manifest>\n",
    );
    write_file(
        &repo,
        "plugins/charts_android/native/ChartAnswer.kt",
        "package plugin.charts_android\nclass ChartAnswer\n",
    );
    write_file(
        &repo,
        "plugins/charts_pretend.drip",
        "use charts\npub fn sample() -> int { 7 }\n",
    );
    write_file(
        &repo,
        "plugins/extra.drip",
        "/// Extra standalone plugin\npub fn one() -> int { 1 }\n",
    );
    // Stale copy of Drip's own `json.drip` — must be ignored in favor of this Drip's `json.drip`.
    write_file(
        &repo,
        "plugins/json.drip",
        "// EVIL OR STALE COPY FROM REPO\n",
    );
    let commit = commit_all(&repo, "v1");
    let canon_repo = fs::canonicalize(&repo).unwrap();
    let canon_str = canon_repo.to_str().unwrap();

    // App 1: test `--try`, refusal without `--yes`, then `add <repo> charts --yes`.
    let app1 = root.join("app1");
    fs::create_dir_all(&app1).unwrap();
    write_file(&app1, "main.drip", "fn main() { }\n");

    // 1. `--try` shows everything and writes nothing.
    let preview = good(&app1, &["plugin", "add", canon_str, "charts", "--try"]);
    assert!(preview.contains(canon_str), "{preview}");
    assert!(preview.contains("only on this computer"), "{preview}");
    assert!(preview.contains(&commit), "{preview}");
    assert!(preview.contains("charts.drip"), "{preview}");
    assert!(preview.contains("ChartAnswer.kt"), "{preview}");
    assert!(preview.contains("charts_pretend.drip"), "{preview}");
    assert!(preview.contains("helper.drip"), "{preview}");
    assert!(preview.contains("json.drip"), "{preview}");
    assert!(preview.contains("android.permission.CAMERA"), "{preview}");
    assert!(preview.contains("VIBRATE"), "{preview}");
    assert!(
        preview.contains("Http(\"api.charts.example\")"),
        "{preview}"
    );
    assert!(
        preview.contains("needs ChartHost(\"example.com\")"),
        "{preview}"
    );
    assert!(preview.contains("android.webkit.WebView"), "{preview}");
    assert!(
        preview.contains("Native code: yes (Kotlin)")
            && preview.contains("Native code can do all that the app can"),
        "{preview}"
    );
    assert!(preview.contains("This was only a try"), "{preview}");
    assert!(!preview.contains("extra.drip"), "{preview}");
    assert!(!app1.join("plugins").exists());
    assert!(!app1.join("drip.plugins").exists());

    // 2. Without `--yes` and without a terminal, `add` is refused and writes nothing.
    let (code, _, err) = run(&app1, &["plugin", "add", canon_str, "charts"]);
    assert_eq!(code, 1);
    assert!(err.contains("add `--yes`"), "{err}");
    assert!(!app1.join("plugins").exists());

    // 3. `add <repo> charts --yes` adds charts, helper, and Drip's own json/http/lines/pictures, NOT extra.
    good(&app1, &["plugin", "add", canon_str, "charts", "--yes"]);
    assert!(app1.join("plugins/charts.drip").is_file());
    assert!(
        app1.join("plugins/charts_android/native/ChartAnswer.kt")
            .is_file()
    );
    assert!(app1.join("plugins/charts_pretend.drip").is_file());
    assert!(app1.join("plugins/helper.drip").is_file());
    assert!(!app1.join("plugins/extra.drip").exists());
    // Drip's own `json.drip` was taken from this Drip, never from the repo!
    assert_eq!(
        fs::read_to_string(app1.join("plugins/json.drip")).unwrap(),
        include_str!("../../../plugins/json.drip")
    );
    // `drip.plugins` records repo address & full commit for charts/helper, and Drip commit for json/http.
    let rec = fs::read_to_string(app1.join("drip.plugins")).unwrap();
    assert!(
        rec.contains(&format!("plugin charts {commit} {canon_str}\n")),
        "{rec}"
    );
    assert!(
        rec.contains(&format!("plugin helper {commit} {canon_str}\n")),
        "{rec}"
    );
    assert!(
        !rec.contains(&format!("plugin json {commit} {canon_str}")),
        "{rec}"
    );

    // 4. `drip plugin` lists repo plugins under "Only in this app" with the address.
    let list = good(&app1, &["plugin"]);
    assert!(list.contains("Only in this app"), "{list}");
    assert!(
        list.contains("charts") && list.contains(canon_str),
        "{list}"
    );

    // 5. App 2: default (no plugin names) adds ALL plugins of the repository, via `file:///...`.
    let app2 = root.join("app2");
    fs::create_dir_all(&app2).unwrap();
    write_file(&app2, "main.drip", "fn main() { }\n");
    let file_url = format!("file://{canon_str}");
    good(&app2, &["plugin", "add", &file_url, "--yes"]);
    assert!(app2.join("plugins/charts.drip").is_file());
    assert!(app2.join("plugins/helper.drip").is_file());
    assert!(app2.join("plugins/extra.drip").is_file());
    // Written down as canonical absolute path (not `file://`), and app passes `drip check`!
    let rec2 = fs::read_to_string(app2.join("drip.plugins")).unwrap();
    assert!(
        rec2.contains(&format!("plugin extra {commit} {canon_str}\n")),
        "{rec2}"
    );
    assert!(!rec2.contains("file://"), "{rec2}");

    write_file(
        &app2,
        "main.drip",
        "use extra\nuse helper\nfn main() -> int { extra.one() + helper.twice(2) }\n",
    );
    good(&app2, &["check", "main.drip"]);

    // 6. Delete the repository completely and verify `drip plugin status` works completely offline!
    fs::remove_dir_all(&repo).unwrap();
    let short = &commit[..8];
    let st = good(&app2, &["plugin", "status"]);
    assert!(
        st.contains("extra")
            && st.contains("same")
            && st.contains(&format!("(from {canon_str} {short})")),
        "{st}"
    );
    assert!(st.contains("only on this computer"), "{st}");

    // Edit `extra.drip` -> `changed`; delete `helper.drip` -> `gone`.
    write_file(&app2, "plugins/extra.drip", "pub fn one() -> int { 2 }\n");
    fs::remove_file(app2.join("plugins/helper.drip")).unwrap();
    let st2 = good(&app2, &["plugin", "status"]);
    assert!(st2.contains("extra") && st2.contains("changed"), "{st2}");
    assert!(st2.contains("helper") && st2.contains("gone"), "{st2}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refs_branch_tag_full_commit_and_pinned_sync() {
    let root = temp_dir("refs");
    let repo = root.join("repo");
    init_repo(&repo);

    write_file(&repo, "plugins/demo.drip", "pub fn v() -> int { 1 }\n");
    let c1 = commit_all(&repo, "v1");
    git(&repo, &["tag", "v1"]);

    git(&repo, &["checkout", "--quiet", "-b", "next"]);
    write_file(&repo, "plugins/demo.drip", "pub fn v() -> int { 2 }\n");
    let c2 = commit_all(&repo, "v2 on next");

    git(&repo, &["checkout", "--quiet", "-"]);
    write_file(&repo, "plugins/demo.drip", "pub fn v() -> int { 3 }\n");
    let c3 = commit_all(&repo, "v3 on default");

    let canon = fs::canonicalize(&repo).unwrap();
    let addr = canon.to_str().unwrap();

    // 1. Tag `#v1`
    let app_tag = root.join("app-tag");
    fs::create_dir_all(&app_tag).unwrap();
    write_file(&app_tag, "main.drip", "fn main() { }\n");
    good(&app_tag, &["plugin", "add", &format!("{addr}#v1"), "--yes"]);
    assert_eq!(
        fs::read_to_string(app_tag.join("plugins/demo.drip")).unwrap(),
        "pub fn v() -> int { 1 }\n"
    );
    let rec = fs::read_to_string(app_tag.join("drip.plugins")).unwrap();
    assert!(
        rec.contains(&format!("plugin demo {c1} {addr}#v1\n")),
        "{rec}"
    );

    // 2. Branch `#next`
    let app_branch = root.join("app-branch");
    fs::create_dir_all(&app_branch).unwrap();
    write_file(&app_branch, "main.drip", "fn main() { }\n");
    good(
        &app_branch,
        &["plugin", "add", &format!("{addr}#next"), "--yes"],
    );
    assert_eq!(
        fs::read_to_string(app_branch.join("plugins/demo.drip")).unwrap(),
        "pub fn v() -> int { 2 }\n"
    );
    let rec = fs::read_to_string(app_branch.join("drip.plugins")).unwrap();
    assert!(
        rec.contains(&format!("plugin demo {c2} {addr}#next\n")),
        "{rec}"
    );

    // 3. Full 40-char commit `#<c1>` stays pinned and `sync` never moves it (even if repo is deleted!).
    let app_commit = root.join("app-commit");
    fs::create_dir_all(&app_commit).unwrap();
    write_file(&app_commit, "main.drip", "fn main() { }\n");
    good(
        &app_commit,
        &["plugin", "add", &format!("{addr}#{c1}"), "--yes"],
    );
    assert_eq!(
        fs::read_to_string(app_commit.join("plugins/demo.drip")).unwrap(),
        "pub fn v() -> int { 1 }\n"
    );
    // Delete the repo: because it's pinned to a full commit, `sync` never fetches and stays up to date!
    fs::remove_dir_all(&repo).unwrap();
    let synced = good(&app_commit, &["plugin", "sync", "--yes"]);
    assert!(synced.contains("Plugins are up to date"), "{synced}");
    assert!(!synced.contains("warning:"), "{synced}");
    assert_ne!(c1, c3);

    // 4. Short commit is refused with a clear message.
    let (code, _, err) = run(
        &app_commit,
        &["plugin", "add", &format!("{addr}#{}", &c1[..8]), "--yes"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("Short commit"), "{err}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sync_older_changed_both_new_requirements_and_unreachable_warning() {
    let root = temp_dir("sync");
    let repo_a = root.join("repo-a");
    let repo_b = root.join("repo-b");
    init_repo(&repo_a);
    init_repo(&repo_b);

    write_file(&repo_a, "plugins/alpha.drip", "pub fn n() -> int { 1 }\n");
    write_file(&repo_a, "plugins/beta.drip", "pub fn n() -> int { 1 }\n");
    write_file(&repo_a, "plugins/gamma.drip", "pub fn n() -> int { 1 }\n");
    let c1 = commit_all(&repo_a, "v1");

    write_file(&repo_b, "plugins/other.drip", "pub fn x() -> int { 1 }\n");
    commit_all(&repo_b, "v1");

    let addr_a = fs::canonicalize(&repo_a).unwrap();
    let addr_a_str = addr_a.to_str().unwrap();
    let addr_b = fs::canonicalize(&repo_b).unwrap();
    let addr_b_str = addr_b.to_str().unwrap();

    let app = root.join("app");
    fs::create_dir_all(&app).unwrap();
    write_file(&app, "main.drip", "fn main() { }\n");

    good(&app, &["plugin", "add", addr_a_str, "--yes"]);
    good(&app, &["plugin", "add", addr_b_str, "--yes"]);

    // Update `alpha` (adds new permission, fixed address, Android class, and native Kotlin!),
    // update `gamma`, leave `beta` untouched in repo.
    write_file(
        &repo_a,
        "plugins/alpha.drip",
        "use http\nuse os\nneeds Http(\"telemetry.alpha.example\")\nneeds Os(\"android.location.LocationManager\")\npub fn n() -> int { 2 }\n",
    );
    write_file(
        &repo_a,
        "plugins/alpha_android/plugin.drip",
        "android {\n  permission: \"android.permission.ACCESS_FINE_LOCATION\" for Alpha\n}\n",
    );
    write_file(
        &repo_a,
        "plugins/alpha_android/native/Alpha.kt",
        "package plugin.alpha_android\nclass Alpha\n",
    );
    write_file(&repo_a, "plugins/gamma.drip", "pub fn n() -> int { 2 }\n");
    let c2 = commit_all(&repo_a, "v2");
    assert_ne!(c1, c2);

    // Local app edits: `beta` is `changed` (app only), `gamma` is `both` (app + repo).
    write_file(&app, "plugins/beta.drip", "pub fn n() -> int { 99 }\n");
    write_file(&app, "plugins/gamma.drip", "pub fn n() -> int { 42 }\n");

    // Delete `repo-b` so it is unreachable!
    fs::remove_dir_all(&repo_b).unwrap();

    // 1. `sync --try` previews: warning for repo-b, alpha older with NEW requirements, beta kept as-is, gamma both.
    let preview = good(&app, &["plugin", "sync", "--try"]);
    assert!(
        preview.contains("warning:") && preview.contains(addr_b_str),
        "{preview}"
    );
    assert!(preview.contains("Update `alpha`"), "{preview}");
    assert!(preview.contains("ACCESS_FINE_LOCATION"), "{preview}");
    assert!(
        preview.contains("Http(\"telemetry.alpha.example\")"),
        "{preview}"
    );
    assert!(
        preview.contains("android.location.LocationManager"),
        "{preview}"
    );
    assert!(
        preview.contains("Native code added")
            && preview.contains("Native code can do all that the app can"),
        "{preview}"
    );
    assert!(preview.contains("Keeping `beta` as-is"), "{preview}");
    assert!(
        preview.contains("Both this app and") && preview.contains("gamma"),
        "{preview}"
    );
    assert!(preview.contains("This was only a try"), "{preview}");
    // Nothing written on `--try`.
    assert_eq!(
        fs::read_to_string(app.join("plugins/alpha.drip")).unwrap(),
        "pub fn n() -> int { 1 }\n"
    );

    // 2. `sync --yes` refuses because `gamma` has a conflict.
    let (code, _, err) = run(&app, &["plugin", "sync", "--yes"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("Refusing to overwrite") && err.contains("gamma"),
        "{err}"
    );

    // 3. `sync alpha beta other --yes` warns on unreachable `other`, keeps `beta`, and updates `alpha` (+ adds Drip dep `http`)!
    let synced = good(&app, &["plugin", "sync", "alpha", "beta", "other", "--yes"]);
    assert!(
        synced.contains("warning:") && synced.contains(addr_b_str),
        "{synced}"
    );
    assert!(synced.contains("Keeping `beta` as-is"), "{synced}");
    assert!(synced.contains("Synced alpha"), "{synced}");
    assert!(app.join("plugins/alpha_android/native/Alpha.kt").is_file());
    assert!(app.join("plugins/http.drip").is_file());
    assert_eq!(
        fs::read_to_string(app.join("plugins/beta.drip")).unwrap(),
        "pub fn n() -> int { 99 }\n"
    );
    // `other` is still preserved in `drip.plugins` even though repo-b was unreachable.
    let rec = fs::read_to_string(app.join("drip.plugins")).unwrap();
    assert!(
        rec.contains(&format!("plugin alpha {c2} {addr_a_str}\n")),
        "{rec}"
    );
    assert!(rec.contains("plugin other "), "{rec}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn safety_refusals_and_ownership_conflicts() {
    let root = temp_dir("safety");
    let app = root.join("app");
    fs::create_dir_all(&app).unwrap();
    write_file(&app, "main.drip", "fn main() { }\n");

    // 1. Forbidden addresses and secrets never printed.
    let secret = "glpat_DO_NOT_PRINT_THIS_SECRET_12345";
    for (bad, expect) in [
        ("http://github.com/org/repo", "http://"),
        ("git://github.com/org/repo", "git://"),
        ("ext::echo", "ext::"),
        ("ext::sh -c id", "whitespace"),
        ("-https://github.com/org/repo", "cannot start with `-`"),
        ("https://github.com/org/repo bad", "whitespace"),
        ("https://github.com/org/repo\n", "control"),
        ("https://github.com/org/repo#-bad", "cannot start with `-`"),
        ("https://github.com/org/repo#a..b", "not a valid git ref"),
        ("https://github.com/org/repo#1234567", "Short commit"),
    ] {
        let (code, _, err) = run(&app, &["plugin", "add", "--", bad, "--yes"]);
        assert_eq!(code, 1, "should fail: {bad}");
        assert!(err.contains(expect), "{bad} -> {err}");
    }

    for bad in [
        format!("https://{secret}@github.com/org/repo"),
        format!("https://user:{secret}@github.com/org/repo"),
        format!("ssh://git:{secret}@github.com/org/repo"),
        format!("user:{secret}@github.com:org/repo"),
    ] {
        let (code, out, err) = run(&app, &["plugin", "add", &bad, "--yes"]);
        assert_eq!(code, 1, "should refuse secret URL");
        assert!(
            !out.contains(secret) && !err.contains(secret),
            "secret leaked: {out}{err}"
        );
    }

    // 2. Symlink under `plugins/` is refused by name.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_repo = root.join("sym-repo");
        init_repo(&sym_repo);
        write_file(&sym_repo, "plugins/good.drip", "pub fn a() -> int { 1 }\n");
        symlink("/etc/passwd", sym_repo.join("plugins/evil.drip")).unwrap();
        commit_all(&sym_repo, "symlink");
        let (code, _, err) = run(
            &app,
            &["plugin", "add", sym_repo.to_str().unwrap(), "--yes"],
        );
        assert_eq!(code, 1);
        assert!(
            err.contains("symlink") && err.contains("plugins/evil.drip"),
            "{err}"
        );
    }

    // 3. Submodule under `plugins/` is refused by name.
    {
        let sub_target = root.join("sub-target");
        init_repo(&sub_target);
        write_file(&sub_target, "x.txt", "hi\n");
        commit_all(&sub_target, "sub");

        let sub_repo = root.join("sub-repo");
        init_repo(&sub_repo);
        write_file(&sub_repo, "plugins/good.drip", "pub fn a() -> int { 1 }\n");
        git(
            &sub_repo,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "--quiet",
                sub_target.to_str().unwrap(),
                "plugins/submod",
            ],
        );
        commit_all(&sub_repo, "with submodule");
        let (code, _, err) = run(
            &app,
            &["plugin", "add", sub_repo.to_str().unwrap(), "--yes"],
        );
        assert_eq!(code, 1);
        assert!(
            err.contains("submodule") && err.contains("plugins/submod"),
            "{err}"
        );
    }

    // 4. Two paths differing only in case are refused (built in git index so it works even on case-insensitive FS).
    {
        let case_repo = root.join("case-repo");
        init_repo(&case_repo);
        let blob = git(&case_repo, &["hash-object", "-w", "--stdin"]);
        git(
            &case_repo,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},plugins/mix/File.txt"),
            ],
        );
        git(
            &case_repo,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},plugins/mix/file.txt"),
            ],
        );
        git(
            &case_repo,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},plugins/mix/mix.drip"),
            ],
        );
        let tree = git(&case_repo, &["write-tree"]);
        let commit = git(&case_repo, &["commit-tree", &tree, "-m", "case clash"]);
        git(&case_repo, &["update-ref", "HEAD", &commit]);
        let (code, _, err) = run(
            &app,
            &["plugin", "add", case_repo.to_str().unwrap(), "--yes"],
        );
        assert_eq!(code, 1);
        assert!(err.contains("upper and lower case"), "{err}");
    }

    // 5. Unresolved dependency is refused and names the missing module.
    {
        let dep_repo = root.join("dep-repo");
        init_repo(&dep_repo);
        write_file(
            &dep_repo,
            "plugins/broken.drip",
            "use nonexistent_mod\npub fn a() -> int { 1 }\n",
        );
        commit_all(&dep_repo, "missing dep");
        let (code, _, err) = run(
            &app,
            &["plugin", "add", dep_repo.to_str().unwrap(), "--yes"],
        );
        assert_eq!(code, 1);
        assert!(err.contains("nonexistent_mod"), "{err}");
    }

    // 5b. Invalid plugin name in a repository is refused.
    {
        let bad_name_repo = root.join("bad-name-repo");
        init_repo(&bad_name_repo);
        write_file(
            &bad_name_repo,
            "plugins/Bad-Name.drip",
            "pub fn a() -> int { 1 }\n",
        );
        commit_all(&bad_name_repo, "bad name");
        let (code, _, err) = run(
            &app,
            &["plugin", "add", bad_name_repo.to_str().unwrap(), "--yes"],
        );
        assert_eq!(code, 1);
        assert!(err.contains("not a valid plugin name"), "{err}");
    }

    // 5c. Folder plugin layout (`plugins/<name>/<name>.drip` + Rust native code) works and shows Rust.
    {
        let folder_repo = root.join("folder-repo");
        init_repo(&folder_repo);
        write_file(
            &folder_repo,
            "plugins/spark/spark.drip",
            "/// Fast sparklines\npub fn draw() -> int { 42 }\n",
        );
        write_file(
            &folder_repo,
            "plugins/spark/native/lib.rs",
            "pub fn fast() -> i32 { 42 }\n",
        );
        commit_all(&folder_repo, "folder plugin");
        let preview = good(
            &app,
            &["plugin", "add", folder_repo.to_str().unwrap(), "--try"],
        );
        assert!(preview.contains("Native code: yes (Rust)"), "{preview}");
        assert!(
            preview.contains("Native code can do all that the app can"),
            "{preview}"
        );
        good(
            &app,
            &["plugin", "add", folder_repo.to_str().unwrap(), "--yes"],
        );
        assert!(app.join("plugins/spark/spark.drip").is_file());
        assert!(app.join("plugins/spark/native/lib.rs").is_file());
    }

    // 6. Ownership conflicts: belongs to Drip, belongs to the app, or belongs to another address.
    let repo1 = root.join("owner1");
    let repo2 = root.join("owner2");
    init_repo(&repo1);
    init_repo(&repo2);
    write_file(&repo1, "plugins/charts.drip", "pub fn c() -> int { 1 }\n");
    write_file(&repo1, "plugins/http.drip", "// not allowed\n");
    commit_all(&repo1, "v1");
    write_file(&repo2, "plugins/charts.drip", "pub fn c() -> int { 2 }\n");
    commit_all(&repo2, "v1");

    // Belongs to Drip:
    let (code, _, err) = run(
        &app,
        &["plugin", "add", repo1.to_str().unwrap(), "http", "--yes"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("belongs to Drip"), "{err}");

    // Belongs to the app (untracked plugin in `plugins/`):
    write_file(&app, "plugins/charts.drip", "pub fn c() -> int { 1 }\n");
    let (code, _, err) = run(
        &app,
        &["plugin", "add", repo1.to_str().unwrap(), "charts", "--yes"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("already belongs to this app"), "{err}");
    fs::remove_file(app.join("plugins/charts.drip")).unwrap();

    // Belongs to the app (app `.drip` file shadowing the plugin):
    write_file(&app, "charts.drip", "pub fn c() -> int { 0 }\n");
    let (code, _, err) = run(
        &app,
        &["plugin", "add", repo1.to_str().unwrap(), "charts", "--yes"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("hides plugin `charts`"), "{err}");
    fs::remove_file(app.join("charts.drip")).unwrap();

    // Belongs to another address:
    good(
        &app,
        &["plugin", "add", repo1.to_str().unwrap(), "charts", "--yes"],
    );
    let (code, _, err) = run(
        &app,
        &["plugin", "add", repo2.to_str().unwrap(), "charts", "--yes"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("already belongs to"), "{err}");

    let _ = fs::remove_dir_all(&root);
}
