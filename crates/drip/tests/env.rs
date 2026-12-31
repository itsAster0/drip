//! End-to-end tests for build-time environment values: `drip env`, `drip check`, `drip test`,
//! `drip build`, `drip release`, `drip fmt` and `drip lsp`. Verifies values never leak.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("env-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Dir(folder)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.0.join(rel)).unwrap()
    }

    fn read_bytes(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.0.join(rel)).unwrap()
    }

    fn drip(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_drip"));
        cmd.current_dir(&self.0)
            .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("API_URL")
            .env_remove("MAPS_ID")
            .env_remove("PAGE_SIZE")
            .env_remove("ENABLE_BETA")
            .env_remove("API_SECRET");
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.args(args).output().unwrap();
        (
            out.status.success(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }
}

#[test]
fn drip_env_lists_origins_and_writes_example_without_values() {
    let dir = Dir::new("list");
    dir.write(
        "app.drip",
        "/// Base server host.\nenv API_URL: text\nenv MAPS_ID: text?\nenv PAGE_SIZE: int = 20\nenv MISSING_ONE: text\nfn main() -> text { API_URL }\n",
    );
    let secret_env = "PROC_SECRET_VALUE_111";
    let secret_dotenv = "DOTENV_SECRET_VALUE_222";
    dir.write(
        ".env",
        &format!("API_URL={secret_dotenv}\nMAPS_ID={secret_dotenv}\n"),
    );

    let (ok, out, err) = dir.drip(&["env", "app.drip"], &[("API_URL", secret_env)]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("API_URL: text  (environment)"), "{out}");
    assert!(out.contains("MAPS_ID: text?  (.env:2)"), "{out}");
    assert!(out.contains("PAGE_SIZE: int  (default)"), "{out}");
    assert!(out.contains("MISSING_ONE: text  (missing)"), "{out}");
    assert!(!out.contains(secret_env), "leaked process value: {out}");
    assert!(!out.contains(secret_dotenv), "leaked dotenv value: {out}");

    let (ok, out, err) = dir.drip(
        &["env", "app.drip", "--example"],
        &[("API_URL", secret_env)],
    );
    assert!(ok, "{out}{err}");
    let example = dir.read(".env.example");
    assert!(
        example.contains("# Base server host.\n# text\nAPI_URL=\n"),
        "{example}"
    );
    assert!(
        example.contains("# text?, optional\nMAPS_ID=\n"),
        "{example}"
    );
    assert!(
        example.contains("# int, has default\nPAGE_SIZE=\n"),
        "{example}"
    );
    assert!(
        !example.contains(secret_env),
        "leaked in example: {example}"
    );
    assert!(
        !example.contains(secret_dotenv),
        "leaked in example: {example}"
    );
}

#[test]
fn check_json_w09_promotion_and_no_value_leaks() {
    let dir = Dir::new("check");
    dir.write(
        "app.drip",
        "env API_URL: text\nenv PORT: int\nenv MAPS_ID: text?\nenv API_SECRET: text = \"pub\"\nfn main() -> int { PORT }\n",
    );
    let bad_val = "DO_NOT_LEAK_BAD_INT_777";
    let (ok, out, err) = dir.drip(&["check", "app.drip", "--json"], &[("PORT", bad_val)]);
    assert!(!ok);
    let both = format!("{out}{err}");
    assert!(both.contains("E098"), "{both}");
    assert!(both.contains("W09"), "{both}");
    assert!(both.contains("W10"), "{both}");
    assert!(!both.contains(bad_val), "leaked value in JSON: {both}");

    // Valid required values, missing optional -> passes with W09, fails with --error W09.
    let (ok, out, err) = dir.drip(
        &["check", "app.drip"],
        &[("API_URL", "in.example"), ("PORT", "8080")],
    );
    assert!(ok, "{out}{err}");
    assert!(out.contains("W09"), "{out}");

    let (ok, out, err) = dir.drip(
        &["check", "app.drip", "--error", "W09"],
        &[("API_URL", "in.example"), ("PORT", "8080")],
    );
    assert!(!ok, "{out}{err}");
    assert!(out.contains("W09"), "{out}");
}

#[test]
fn drip_test_ignores_process_and_dotenv_and_uses_test_env() {
    let dir = Dir::new("test-isolation");
    dir.write(
        "app.drip",
        "env API_URL: text\nenv PAGE_SIZE: int = 20\npub fn label() -> text { \"{API_URL}:{PAGE_SIZE}\" }\n",
    );
    dir.write(
        "app_test.drip",
        "use app\ntest env API_URL = \"test.in.example\"\ntest \"uses test env\" {\n  check(app.label() == \"test.in.example:20\")\n}\n",
    );
    dir.write(".env", "API_URL=dotenv.in.example\nPAGE_SIZE=99\n");

    let (ok, out, err) = dir.drip(
        &["test", "app_test.drip"],
        &[("API_URL", "process.in.example"), ("PAGE_SIZE", "77")],
    );
    assert!(ok, "{out}{err}");
    assert!(out.contains("1 passed"), "{out}");

    // Missing test env must fail even when process env and .env provide the name.
    dir.write(
        "app_test.drip",
        "use app\ntest \"fails without test env\" {\n  check(app.label() != \"\")\n}\n",
    );
    let (ok, out, err) = dir.drip(
        &["test", "app_test.drip"],
        &[("API_URL", "process.in.example")],
    );
    assert!(!ok, "{out}{err}");
    assert!(err.contains("API_URL"), "{err}");
    assert!(!err.contains("process.in.example"), "leaked: {err}");
    assert!(!err.contains("dotenv.in.example"), "leaked: {err}");
}

#[test]
fn build_is_reproducible_and_removes_dead_bool_branch() {
    let dir = Dir::new("build");
    dir.write(
        "app.drip",
        "env ENABLE_BETA: bool\nfn main() -> text {\n  if ENABLE_BETA { \"BETA_ONLY_CODE\" } else { \"PROD_CODE\" }\n}\n",
    );
    let env = [("ENABLE_BETA", "false")];
    let (ok, out, err) = dir.drip(&["build", "app.drip", "out/one"], &env);
    assert!(ok, "{out}{err}");
    let (ok, out, err) = dir.drip(&["build", "app.drip", "out/two"], &env);
    assert!(ok, "{out}{err}");
    let one = dir.read_bytes("out/one");
    let two = dir.read_bytes("out/two");
    assert_eq!(one, two, "reproducible build mismatch");
    assert!(!one.windows(14).any(|w| w == b"BETA_ONLY_CODE"));
    assert!(one.windows(9).any(|w| w == b"PROD_CODE"));
}

#[test]
fn release_tracks_env_changes_omissions_and_newly_missing_without_leaking_values() {
    let dir = Dir::new("release");
    dir.write(
        "plugins/http.drip",
        "pub effect Http(host: text) { get(url: text) -> text! }\n",
    );
    dir.write(
        "plugins/http_android/http_android.drip",
        "use http\nanswer Http\n",
    );
    dir.write(
        "plugins/http_android/plugin.drip",
        "android {\n  permission: \"android.permission.INTERNET\" for Http\n}\n",
    );
    dir.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer",
    );
    dir.write(
        "AndroidManifest.xml",
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example\">\n  <uses-sdk android:minSdkVersion=\"26\" />\n  <uses-permission android:name=\"android.permission.INTERNET\" />\n</manifest>\n",
    );
    dir.write(
        "app.drip",
        "use http\nenv API_HOST: text\nenv MAPS_ID: text?\nneeds Http(API_HOST)\nsaved found = \"\"\nfn main() {\n  found = Http.get(\"/\") else { return }\n}\n",
    );
    let (ok, out, err) = dir.drip(&["keys", "app.drip", "--no-passphrase"], &[]);
    assert!(ok, "{out}{err}");

    let host_v1 = "v1.in.example";
    let maps_v1 = "MAPS_VAL_ONE_999";
    let host_v2 = "v2.in.example";

    // Optional omission without --yes stops in non-interactive release (asks on optional omissions).
    let (ok, out, err) = dir.drip(
        &["release", "app.drip", "AndroidManifest.xml"],
        &[("API_HOST", host_v1)],
    );
    assert!(!ok, "{out}{err}");
    assert!(
        out.contains("MAPS_ID") || err.contains("MAPS_ID"),
        "{out}{err}"
    );
    assert!(err.contains("--yes"), "{err}");

    // Release 1 with both values present.
    let (ok, out, err) = dir.drip(
        &["release", "app.drip", "AndroidManifest.xml", "--yes"],
        &[("API_HOST", host_v1), ("MAPS_ID", maps_v1)],
    );
    assert!(ok, "{out}{err}");
    let env_file_1 = dir.read("release/sent/1.env");
    assert!(env_file_1.starts_with("salt "), "{env_file_1}");
    assert!(
        !env_file_1.contains(host_v1),
        "leaked host in 1.env: {env_file_1}"
    );
    assert!(
        !env_file_1.contains(maps_v1),
        "leaked maps in 1.env: {env_file_1}"
    );

    // Release 2 with MAPS_ID newly missing must stop!
    let (ok, out, err) = dir.drip(
        &["release", "app.drip", "AndroidManifest.xml", "--yes"],
        &[("API_HOST", host_v1)],
    );
    assert!(!ok, "{out}{err}");
    assert!(
        err.contains("MAPS_ID") && err.contains("missing now"),
        "{err}"
    );
    assert!(!err.contains(maps_v1), "leaked maps_v1: {err}");

    // Release 2 with API_HOST changed lists changed name using release 1's salt and writes a fresh salt.
    let (ok, out, err) = dir.drip(
        &["release", "app.drip", "AndroidManifest.xml", "--yes"],
        &[("API_HOST", host_v2), ("MAPS_ID", maps_v1)],
    );
    assert!(ok, "{out}{err}");
    assert!(
        out.contains("Changed environment names since release 1:"),
        "{out}"
    );
    assert!(out.contains("  API_HOST"), "{out}");
    assert!(!out.contains("  MAPS_ID"), "{out}");
    assert!(
        !out.contains(maps_v1),
        "leaked maps value in release output: {out}{err}"
    );

    let env_file_2 = dir.read("release/sent/2.env");
    assert_ne!(
        env_file_1.lines().next(),
        env_file_2.lines().next(),
        "release 2 must use a fresh salt"
    );
    assert!(!env_file_2.contains(host_v2), "leaked host_v2 in 2.env");
    assert!(!env_file_2.contains(maps_v1), "leaked maps_v1 in 2.env");
}

#[test]
fn lsp_hover_on_env_never_shows_value() {
    let dir = Dir::new("lsp");
    let secret = "LSP_HIDDEN_VALUE_555";
    dir.write(".env", &format!("API_URL={secret}\n"));
    let code = "env API_URL: text\nfn main() -> text { API_URL }\n";
    dir.write("app.drip", code);
    let uri = format!("file://{}", dir.0.join("app.drip").display());

    let frame = |body: &str| format!("Content-Length: {}\r\n\r\n{body}", body.len());
    let mut input = String::new();
    input +=
        &frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#);
    input += &frame(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"drip","version":1,"text":"env API_URL: text\nfn main() -> text {{ API_URL }}\n"}}}}}}"#
    ));
    input += &frame(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":1,"character":22}}}}}}"#
    ));
    input += &frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":null}"#);
    input += &frame(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#);

    let mut child = Command::new(env!("CARGO_BIN_EXE_drip"))
        .arg("lsp")
        .current_dir(&dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("env API_URL: text"), "{text}");
    assert!(!text.contains(secret), "LSP leaked env value: {text}");
}

#[test]
fn computed_text_setting_out_of_range_uses_setting_value_end_to_end() {
    let dir = Dir::new("text-bounds");
    dir.write(
        "plugins/wire.drip",
        "pub settings {\n  /// Tag name.\n  tag: text = \"default-tag\" from 4 to 12\n  /// Plugin default label.\n  label: text = \"plugin-def\" from 4 to 12\n}\npub effect Wire {\n  send(tag: text = settings.tag, label: text = settings.label) -> text\n}\ntest answer Wire {\n  send(tag: text, label: text) -> text { \"{tag}|{label}\" }\n}\n",
    );
    dir.write(
        "app.drip",
        "use wire\nsettings wire { tag: \"app-tag\" }\nfn pick(n: int) -> text { if n == 0 { \"x\" } else if n == 1 { \"too-long-tag-value\" } else { \"valid\" } }\ntest \"out of range text uses setting fallback\" {\n  check(Wire.send(tag: pick(0), label: pick(0)) == \"app-tag|plugin-def\")\n  check(Wire.send(tag: pick(1), label: pick(1)) == \"app-tag|plugin-def\")\n  check(Wire.send(tag: pick(2), label: pick(2)) == \"valid|valid\")\n}\n",
    );
    let (ok, out, err) = dir.drip(&["test", "app.drip"], &[]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("1 passed"), "{out}");
}

#[test]
fn unreadable_dotenv_is_e098_not_defaults() {
    let dir = Dir::new("unreadable-dotenv");
    dir.write(
        "app.drip",
        "env PAGE_SIZE: int = 20\nfn main() -> int { PAGE_SIZE }\n",
    );
    std::fs::create_dir(dir.0.join(".env")).unwrap();

    let (ok, out, err) = dir.drip(&["check", "app.drip"], &[]);
    let both = format!("{out}{err}");
    assert!(
        !ok,
        "directory .env must fail check, not use defaults: {both}"
    );
    assert!(
        both.contains("E098") && both.contains(".env: could not read"),
        "{both}"
    );

    let (ok, out, err) = dir.drip(&["env", "app.drip"], &[]);
    let both = format!("{out}{err}");
    assert!(!ok, "directory .env must fail drip env: {both}");
    assert!(both.contains(".env: could not read"), "{both}");

    let (ok, out, err) = dir.drip(&["build", "app.drip", "out/app"], &[]);
    let both = format!("{out}{err}");
    assert!(!ok, "directory .env must fail build: {both}");
    assert!(both.contains("E098"), "{both}");
}

#[test]
fn main_drip_rejects_own_limits_and_env_but_uses_beside_app_drip() {
    let dir = Dir::new("main-alone");
    dir.write(
        "main.drip",
        "memory 64 MB\nenv PAGE_SIZE: int = 20\nfn main() -> int { PAGE_SIZE }\n",
    );
    let (ok, out, err) = dir.drip(&["check", "main.drip"], &[]);
    let both = format!("{out}{err}");
    assert!(!ok, "main.drip alone must refuse limits and env: {both}");
    assert!(
        both.contains("E097") && both.contains("Only app.drip sets limits"),
        "{both}"
    );
    assert!(
        both.contains("E098") && both.contains("Only app.drip declares environment names"),
        "{both}"
    );

    let dir = Dir::new("main-with-app");
    dir.write("app.drip", "memory 64 MB\npub env PAGE_SIZE: int = 20\n");
    dir.write("main.drip", "use app\nfn main() -> int { app.PAGE_SIZE }\n");
    let (ok, out, err) = dir.drip(&["check", "main.drip"], &[]);
    assert!(ok, "{out}{err}");
    let (ok, out, err) = dir.drip(&["settings", "main.drip"], &[]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("64 MB"), "{out}");
    let (ok, out, err) = dir.drip(&["env", "main.drip"], &[]);
    assert!(ok, "{out}{err}");
    assert!(
        out.contains("PAGE_SIZE") && out.contains("default"),
        "{out}"
    );
}
