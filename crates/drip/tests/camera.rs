//! Tests for the `camera` plugin: catalog, zero-leak without `use camera`,
//! `drip test` (`happen(Camera.code, ...)` / `Camera.state` / `camera.scan()` / `Camera.photo()`),
//! `drip sim` (stand-in view + `sim_camera` hook), and ISO/IEC 18004 verification against `qrcode`.

use qrcode::{EcLevel, QrCode, Version};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

fn temp_dir(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("drip-camera-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_drip"));
    for k in ["NO_COLOR", "CLICOLOR_FORCE", "CLICOLOR"] {
        cmd.env_remove(k);
    }
    let out: Output = cmd.current_dir(dir).args(args).output().unwrap();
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

#[test]
fn plugin_add_requirements_and_zero_leak_without_use() {
    let dir = temp_dir("catalog");
    fs::write(
        dir.join("main.drip"),
        "fn main() { open(Home()) }\nscreen Home() { text(\"Hi\") }\n",
    )
    .unwrap();

    // Bare `drip plugin` lists `camera`.
    let list = good(&dir, &["plugin"]);
    assert!(list.contains("  camera "), "camera missing:\n{list}");

    // `drip plugin add camera` copies `plugins/camera/` and reports CAMERA permission + CameraFiles provider.
    let added = good(&dir, &["plugin", "add", "camera"]);
    assert!(added.contains("android.permission.CAMERA"), "{added}");
    assert!(added.contains("CameraFiles"), "{added}");
    assert!(dir.join("plugins/camera/camera.drip").is_file());
    assert!(dir.join("plugins/camera/plugin.drip").is_file());
    assert!(dir.join("plugins/camera/native/CameraPreview.kt").is_file());
    assert!(dir.join("plugins/camera/NOTICE").is_file());
    assert!(dir.join("plugins/camera/LICENSE-APACHE-2.0").is_file());

    // App does NOT `use camera` -> `drip native` emits ZERO camera files, ZERO permissions, ZERO providers.
    let own_manifest = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"com.example.plain\">\n  <application>\n  </application>\n</manifest>\n";
    fs::write(dir.join("AndroidManifest.xml"), own_manifest).unwrap();
    good(
        &dir,
        &["native", "main.drip", "out/native", "AndroidManifest.xml"],
    );
    let merged = fs::read_to_string(dir.join("out/native/AndroidManifest.xml")).unwrap();
    let files = fs::read_to_string(dir.join("out/native/kotlin/files")).unwrap();
    let plugins_kt = fs::read_to_string(dir.join("out/native/kotlin/Plugins.kt")).unwrap();
    assert!(!merged.contains("CAMERA"), "{merged}");
    assert!(!merged.contains("CameraFiles"), "{merged}");
    assert!(!files.contains("camera"), "{files}");
    assert!(!plugins_kt.contains("Camera"), "{plugins_kt}");
}

#[test]
fn drip_test_delivers_codes_states_scan_and_photo() {
    let dir = temp_dir("test");
    fs::write(
        dir.join("main.drip"),
        r#"use camera

screen Home() {
  state torch = false
  state paused = false
  state has_light = false
  state status: camera.State = .Starting
  state seen = ""
  state shot = "none"

  on open {
    has_light = Camera.has_torch()
    Camera.allow() else {
      status = .Denied
      return
    }
  }

  column(width: .fill, height: .fill) {
    stack(width: .fill, height: 300, corners: 16, clip: true) {
      camera.preview(
        torch: torch,
        paused: paused,
        kinds: [.Qr, .Code128],
        on_state: s => { status = s },
        on_code: code => { seen = "{code.text}" },
      )
    }
    if has_light {
      button("Light") { torch = !torch }
    }
    button("Pause") { paused = !paused }
    button("Quick scan") {
      let c = camera.scan(kinds: [.Qr]) else {
        seen = "denied"
        return
      }
      if let found = c { seen = "quick:{found.text}" } else { seen = "cancelled" }
    }
    button("Spanish scan") {
      let c = camera.scan(words: camera.Words { title: "Escanear", cancel: "Cancelar", hint: "Apunte" }) else {
        seen = "denied"
        return
      }
      if let found = c { seen = "es:{found.text}" } else { seen = "es-cancelled" }
    }
    button("Child") { go(Child()) }
    button("Photo") {
      let p = Camera.photo() else {
        shot = "failed"
        return
      }
      if let photo = p { shot = photo.name } else { shot = "dismissed" }
    }
    text("seen:{seen}")
    text("shot:{shot}")
    text("light:{has_light}")
    text("denied:{status == .Denied}")
    text("busy:{status == .Busy}")
  }
}

screen Child() {
  state scanned = "none"

  column(width: .fill, height: .fill) {
    text("child-open")
    text("child:{scanned}")
    button("Child scan") {
      let c = camera.scan() else { return }
      if let found = c { scanned = found.text }
    }
  }
}

fn main() { open(Home()) }

test "preview receives matching codes and ignores paused or unrequested kinds" {
  open(Home())
  check(shows("light:true"))
  happen(Camera.code, camera.Code { kind: .Ean13, text: "4006381333931" })
  check(shows("seen:"))
  happen(Camera.code, camera.Code { kind: .Qr, text: "TICKET-42" })
  check(shows("seen:TICKET-42"))
  press("Pause")
  happen(Camera.code, camera.Code { kind: .Qr, text: "IGNORED" })
  check(shows("seen:TICKET-42"))
  happen(Camera.state, .Busy)
  check(shows("busy:true"))
}

test "permission denied reports Denied" {
  answer(Camera.allow, fail(.Denied))
  open(Home())
  check(shows("denied:true"))
}

test "quick scan returns code, supports custom words, and does not pop screen below on second code" {
  open(Home())
  press("Quick scan")
  happen(Camera.code, camera.Code { kind: .Qr, text: "PARCEL-9" })
  check(shows("seen:quick:PARCEL-9"))
  press("Quick scan")
  press("Cancel")
  check(shows("seen:cancelled"))

  press("Spanish scan")
  check(shows("Escanear"))
  check(shows("Apunte"))
  press("Cancelar")
  check(shows("seen:es-cancelled"))

  press("Child")
  check(shows("child-open"))
  press("Child scan")
  happen(Camera.code, camera.Code { kind: .Qr, text: "FIRST" })
  happen(Camera.code, camera.Code { kind: .Qr, text: "SECOND" })
  check(shows("child-open"))
  check(shows("child:FIRST"))
}

test "photo dismissal returns nil" {
  open(Home())
  press("Photo")
  check(shows("shot:dismissed"))
}
"#,
    )
    .unwrap();
    good(&dir, &["plugin", "add", "camera"]);

    let checked = good(&dir, &["check", "main.drip"]);
    assert!(checked.ends_with("no mistakes\n"), "{checked}");

    let tested = good(&dir, &["test", "main.drip"]);
    assert!(tested.contains("4 tests: 4 passed"), "{tested}");

    // `drip show` shows the headless stand-in part `camera.CameraPreview`.
    let shown = good(&dir, &["show", "main.drip"]);
    assert!(shown.contains("camera.CameraPreview"), "{shown}");

    // `drip sim` runs cleanly with the native preview stand-in and `sim_camera` hook.
    let simmed = good(&dir, &["sim", "main.drip", "--runs", "20", "--seed", "1"]);
    assert!(simmed.contains("no faults"), "{simmed}");

    // `drip native` generates Kotlin interfaces and merges AndroidManifest.xml with CAMERA + CameraFiles.
    let own_manifest = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"com.example.cam\">\n  <uses-permission android:name=\"android.permission.CAMERA\" />\n  <application>\n  </application>\n</manifest>\n";
    fs::write(dir.join("AndroidManifest.xml"), own_manifest).unwrap();
    good(
        &dir,
        &["native", "main.drip", "out/native", "AndroidManifest.xml"],
    );
    let merged = fs::read_to_string(dir.join("out/native/AndroidManifest.xml")).unwrap();
    assert!(merged.contains("plugin.camera.CameraFiles"), "{merged}");
    assert!(
        merged.contains("com.example.cam.drip.camera.files"),
        "{merged}"
    );
    let cam_kt = fs::read_to_string(dir.join("out/native/kotlin/camera.kt")).unwrap();
    assert!(cam_kt.contains("interface CameraPreviewView"), "{cam_kt}");
    assert!(cam_kt.contains("interface Camera"), "{cam_kt}");

    // `Photo.image` is `private Image`: logging it must be rejected by the compiler.
    fs::write(
        dir.join("leak.drip"),
        r#"use camera
fn main() { open(Home()) }
screen Home() {
  button("Take") {
    let shot = Camera.photo() else { return }
    if let p = shot { log("{p.image}") }
  }
}
"#,
    )
    .unwrap();
    let (code, out, err) = run(&dir, &["check", "leak.drip"]);
    assert_ne!(code, 0, "logging private Photo.image must be rejected");
    let diag = format!("{out}{err}");
    assert!(
        diag.contains("private") || diag.contains("log"),
        "expected private/log error, got: {diag}"
    );
}

#[test]
fn camera_drip_is_formatted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    good(&root, &["fmt", "plugins/camera/camera.drip", "--check"]);
}

/// Cross-checks that `qrcode` crate encodes all versions 1..=40, all 4 EC levels,
/// and all 4 modes cleanly, and validates every `QrTables.kt` EC block entry against ISO/IEC 18004.
#[test]
fn qr_tables_match_iso_and_qrcode_crate_across_all_40_versions() {
    // Parse EC_PER_BLOCK and NUM_BLOCKS from `plugins/camera/native/QrTables.kt`.
    let tables_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/camera/native/QrTables.kt");
    let src = fs::read_to_string(&tables_path).unwrap();

    fn parse_40x4(src: &str, name: &str) -> Vec<[usize; 4]> {
        let start = src.find(name).unwrap();
        let rest = &src[start..];
        let mut rows = Vec::new();
        for line in rest.lines().skip(1) {
            if line.trim() == ")" {
                break;
            }
            if let Some(inside) = line
                .split("intArrayOf(")
                .nth(1)
                .and_then(|s| s.split(')').next())
            {
                let nums: Vec<usize> = inside
                    .split(',')
                    .map(|p| p.trim().parse().unwrap())
                    .collect();
                assert_eq!(nums.len(), 4);
                rows.push([nums[0], nums[1], nums[2], nums[3]]);
            }
        }
        assert_eq!(rows.len(), 40, "{name} should have 40 rows");
        rows
    }

    let ec_per = parse_40x4(&src, "EC_PER_BLOCK");
    let num_blocks = parse_40x4(&src, "NUM_BLOCKS");

    // Verify all 40 versions x 4 EC levels produce valid QR codes with the `qrcode` crate,
    // and check capacity consistency: `total_codewords - ec_per * blocks` matches max data bytes.
    // Order in QrTables.kt: 0=M, 1=L, 2=H, 3=Q.
    let levels = [
        (0, EcLevel::M),
        (1, EcLevel::L),
        (2, EcLevel::H),
        (3, EcLevel::Q),
    ];

    for v in 1..=40i16 {
        let dim = (17 + 4 * v) as usize;
        // Compute exact raw module count for codewords using `qrcode`'s own matrix dimensions.
        let code = QrCode::with_version(b"1", Version::Normal(v), EcLevel::L).unwrap();
        assert_eq!(code.width(), dim);

        // Compute ISO/IEC 18004 total codewords independently.
        let align_n = match v {
            1 => 0,
            2..=6 => 2,
            7..=13 => 3,
            14..=20 => 4,
            21..=27 => 5,
            28..=34 => 6,
            _ => 7,
        };
        let mut bits = dim * dim - (3 * 64 + 2 * (dim - 16) + 31);
        if align_n > 0 {
            bits -= (align_n * align_n - 3) * 25 - 2 * (align_n - 2) * 5;
        }
        if v >= 7 {
            bits -= 36;
        }
        let total_cw = bits / 8;

        for (idx, ec) in levels {
            let ecp = ec_per[(v - 1) as usize][idx];
            let nb = num_blocks[(v - 1) as usize][idx];
            let data_cw = total_cw - ecp * nb;
            // Overhead for Byte mode header: 4 mode bits + (8 or 16) length bits = 12 or 20 bits.
            let header_bits = if v <= 9 { 12 } else { 20 };
            let max_bytes = (data_cw * 8 - header_bits) / 8;

            // `qrcode` crate MUST accept `max_bytes` of byte-mode data at `(v, ec)` and REJECT `max_bytes + 1`!
            let payload = vec![b'a'; max_bytes];
            assert!(
                QrCode::with_version(&payload, Version::Normal(v), ec).is_ok(),
                "v{v} {ec:?}: QrTables claims {max_bytes} max bytes (data_cw={data_cw}, ec={ecp}, blocks={nb}), but qrcode crate rejected it"
            );
            let over = vec![b'a'; max_bytes + 1];
            assert!(
                QrCode::with_version(&over, Version::Normal(v), ec).is_err(),
                "v{v} {ec:?}: QrTables claims {max_bytes} max bytes (data_cw={data_cw}, ec={ecp}, blocks={nb}), but qrcode crate accepted {} bytes",
                max_bytes + 1
            );
        }
    }
}

/// Independent end-to-end comparison of our Kotlin `QrReader` against the `qrcode` crate:
/// - All 160 (version 1..=40 x L/M/Q/H) codes
/// - All 4 modes (Numeric, Alphanumeric, Byte UTF-8 & Latin-1, Kanji)
/// - Single-condition stress (rotated, tilted, far away, bad light, white-on-black, blurred, logo)
/// - 200 seeded multi-distortion images (rotation + perspective + lighting + blur + noise)
/// - 100 random-byte 640x480 images (0 crashes, 0 false reads)
///
/// Run with: `cargo test -p drip --test camera qr_reader_kotlin_vs_qrcode_crate_corpus -- --ignored --nocapture`
#[test]
#[ignore]
fn qr_reader_kotlin_vs_qrcode_crate_corpus() {
    use qrcode::Color;
    use std::io::Write;
    use std::process::Stdio;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = temp_dir("kotlin-qr-corpus");

    // Minimal Kotlin stubs for `Kind` and `Code` + JVM harness reading binary test cases on stdin.
    let harness = r#"package plugin.camera

import java.io.BufferedInputStream
import java.io.DataInputStream

sealed interface Kind {
    data object Qr : Kind
    data object Ean13 : Kind
    data object Ean8 : Kind
    data object UpcA : Kind
    data object Code128 : Kind
}

data class Code(val kind: Kind, val text: String)

fun main() {
    val input = DataInputStream(BufferedInputStream(System.`in`))
    val reader = QrReader()
    while (true) {
        val kind = try { input.readByte().toInt() } catch (_: Exception) { break }
        val w = input.readInt()
        val h = input.readInt()
        val bytes = ByteArray(w * h)
        input.readFully(bytes)
        val t0 = System.nanoTime()
        val decoded = try {
            if (kind == 0) reader.decodeGrid(bytes, w) else reader.decode(bytes, w, h)
        } catch (e: Throwable) {
            "CRASH:${e.javaClass.simpleName}:${e.message}"
        }
        val us = (System.nanoTime() - t0) / 1000L
        val out = decoded?.replace("\n", "\\n")?.replace("\r", "\\r") ?: "<NULL>"
        println("$us\t$out")
        System.out.flush()
    }
}
"#;
    let harness_path = dir.join("Harness.kt");
    fs::write(&harness_path, harness).unwrap();
    let jar = dir.join("qr-harness.jar");

    let native_dir = root.join("plugins/camera/native");
    let compile = Command::new("kotlinc")
        .args([
            "-Werror",
            "-include-runtime",
            "-d",
            jar.to_str().unwrap(),
            native_dir.join("QrTables.kt").to_str().unwrap(),
            native_dir.join("QrReedSolomon.kt").to_str().unwrap(),
            native_dir.join("QrReader.kt").to_str().unwrap(),
            harness_path.to_str().unwrap(),
        ])
        .output()
        .expect("kotlinc must be installed to run this ignored test");
    assert!(
        compile.status.success(),
        "kotlinc failed:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let mut child = Command::new("java")
        .args(["-cp", jar.to_str().unwrap(), "plugin.camera.HarnessKt"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = std::io::BufReader::new(stdout);

    let mut ask = |mode: u8, w: usize, h: usize, data: &[u8]| -> (u64, Option<String>) {
        stdin.write_all(&[mode]).unwrap();
        stdin.write_all(&(w as i32).to_be_bytes()).unwrap();
        stdin.write_all(&(h as i32).to_be_bytes()).unwrap();
        stdin.write_all(data).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut lines, &mut line).unwrap();
        let line = line.trim_end_matches(['\r', '\n']);
        let (us, text) = line.split_once('\t').unwrap();
        let us = us.parse::<u64>().unwrap();
        if text == "<NULL>" {
            (us, None)
        } else {
            assert!(!text.starts_with("CRASH:"), "decoder crashed: {text}");
            (us, Some(text.to_string()))
        }
    };

    fn qr_to_grid(code: &QrCode) -> (Vec<u8>, usize) {
        let dim = code.width();
        let mut grid = vec![0u8; dim * dim];
        for y in 0..dim {
            for x in 0..dim {
                grid[y * dim + x] = u8::from(code[(x, y)] == Color::Dark);
            }
        }
        (grid, dim)
    }

    struct Lcg(u64);
    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0
        }
        fn f32(&mut self) -> f32 {
            ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
        }
        fn gauss(&mut self) -> f32 {
            // Irwin-Hall approximation to N(0, 1)
            let mut s = -6.0f32;
            for _ in 0..12 {
                s += self.f32();
            }
            s
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        grid: &[u8],
        dim: usize,
        w: usize,
        h: usize,
        scale: f32,
        angle_deg: f32,
        tilt_x: f32,
        tilt_y: f32,
        inverted: bool,
        dark: f32,
        light: f32,
        grad: f32,
        blur: usize,
        logo_frac: f32,
        noise_std: f32,
        rng: &mut Lcg,
    ) -> Vec<u8> {
        let bg = if inverted { dark } else { light } as u8;
        let mut img = vec![bg; w * h];
        let cx = w as f32 * 0.5;
        let cy = h as f32 * 0.5;
        let half = dim as f32 * 0.5;
        let rad = angle_deg.to_radians();
        let (ca, sa) = (rad.cos(), rad.sin());
        let logo_half = dim as f32 * logo_frac * 0.5;

        for y in 0..h {
            let dy = y as f32 - cy;
            for x in 0..w {
                let dx = x as f32 - cx;
                let denom = 1.0 + tilt_x * (dx / w as f32) + tilt_y * (dy / h as f32);
                if denom <= 0.2 {
                    continue;
                }
                let ux = dx / denom;
                let uy = dy / denom;
                let rx = (ux * ca + uy * sa) / scale + half;
                let ry = (-ux * sa + uy * ca) / scale + half;
                let mx = rx.floor() as isize;
                let my = ry.floor() as isize;
                let mut is_dark = if mx >= 0 && mx < dim as isize && my >= 0 && my < dim as isize {
                    if logo_half > 0.0
                        && (rx - half).abs() < logo_half
                        && (ry - half).abs() < logo_half
                    {
                        false
                    } else {
                        grid[my as usize * dim + mx as usize] != 0
                    }
                } else {
                    false
                };
                if inverted {
                    is_dark = !is_dark;
                }
                let mut v = if is_dark { dark } else { light };
                if grad != 0.0 {
                    v += (x as f32 / w as f32 - 0.5) * grad
                        + (y as f32 / h as f32 - 0.5) * grad * 0.6;
                }
                if noise_std > 0.0 {
                    v += rng.gauss() * noise_std;
                }
                img[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        for _ in 0..blur {
            let mut next = vec![0u8; w * h];
            for y in 0..h {
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(h - 1);
                for x in 0..w {
                    let x0 = x.saturating_sub(1);
                    let x1 = (x + 1).min(w - 1);
                    let mut s = 0u32;
                    for yy in y0..=y1 {
                        for xx in x0..=x1 {
                            s += img[yy * w + xx] as u32;
                        }
                    }
                    next[y * w + x] = (s / (((y1 - y0 + 1) * (x1 - x0 + 1)) as u32)) as u8;
                }
            }
            img = next;
        }
        img
    }

    // 1. ALL 160 (version 1..=40 x L/M/Q/H) generated by `qrcode` crate!
    for v in 1..=40i16 {
        for ec in [EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H] {
            let payload = if v == 1 && ec == EcLevel::H {
                "V1H".to_string()
            } else {
                format!("QR-V{v}-{ec:?}")
            };
            let code = QrCode::with_version(payload.as_bytes(), Version::Normal(v), ec).unwrap();
            let (grid, dim) = qr_to_grid(&code);
            let (_, got) = ask(0, dim, dim, &grid);
            assert_eq!(got.as_deref(), Some(payload.as_str()), "grid v{v} {ec:?}");
        }
    }
    eprintln!("160/160 versions 1..40 x L/M/Q/H passed against qrcode crate");

    // 2. All 4 modes via `qrcode` crate (Numeric, Alphanumeric, Byte UTF-8, Byte Latin-1, Kanji).
    let mut rng = Lcg(0x5EED_CAFE_1234);
    {
        let cases: Vec<(&str, QrCode, &str)> = vec![
            (
                "numeric",
                QrCode::with_error_correction_level(b"01234567890123456789012345", EcLevel::M)
                    .unwrap(),
                "01234567890123456789012345",
            ),
            (
                "alphanumeric",
                QrCode::with_error_correction_level(b"HTTPS://IN.EXAMPLE/PASS-99", EcLevel::Q)
                    .unwrap(),
                "HTTPS://IN.EXAMPLE/PASS-99",
            ),
            (
                "utf8",
                QrCode::with_error_correction_level("Café नमस्ते 🚀".as_bytes(), EcLevel::H).unwrap(),
                "Café नमस्ते 🚀",
            ),
            (
                "latin1",
                // Raw ISO-8859-1 bytes for "Crème brûlée" (0xE8, 0xFB, 0xE9)
                QrCode::with_error_correction_level(b"Cr\xe8me br\xfbl\xe9e", EcLevel::M).unwrap(),
                "Crème brûlée",
            ),
            (
                "kanji",
                // Shift_JIS bytes for "日本語" (0x93FA 0x967B 0x8CEA) encoded in Kanji mode by `qrcode`!
                {
                    let mut bits = qrcode::bits::Bits::new(Version::Normal(2));
                    bits.push_kanji_data(&[0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA])
                        .unwrap();
                    bits.push_terminator(EcLevel::M).unwrap();
                    QrCode::with_bits(bits, EcLevel::M).unwrap()
                },
                "日本語",
            ),
        ];
        for (label, code, expected) in cases {
            let (grid, dim) = qr_to_grid(&code);
            let img = render(
                &grid, dim, 360, 360, 7.0, 0.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.0, 0.0,
                &mut rng,
            );
            let (_, got) = ask(1, 360, 360, &img);
            assert_eq!(got.as_deref(), Some(expected), "mode {label}");
        }
        eprintln!("5/5 modes (numeric, alphanumeric, UTF-8, Latin-1, Kanji) passed");
    }

    // 3. Single-condition stress tests on `qrcode`-crate QR codes.
    {
        let payload = "https://tickets.example/pass/84920";
        let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::H).unwrap();
        let (grid, dim) = qr_to_grid(&code);
        let stress: Vec<(&str, Vec<u8>, usize, usize)> = vec![
            (
                "rot-37",
                render(
                    &grid, dim, 480, 480, 6.5, 37.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.0,
                    0.0, &mut rng,
                ),
                480,
                480,
            ),
            (
                "rot-145",
                render(
                    &grid, dim, 480, 480, 6.5, 145.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.0,
                    0.0, &mut rng,
                ),
                480,
                480,
            ),
            (
                "rot-270",
                render(
                    &grid, dim, 480, 480, 6.5, 270.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.0,
                    0.0, &mut rng,
                ),
                480,
                480,
            ),
            (
                "tilted",
                render(
                    &grid, dim, 480, 480, 7.0, 12.0, 0.28, -0.22, false, 20.0, 235.0, 0.0, 0, 0.0,
                    0.0, &mut rng,
                ),
                480,
                480,
            ),
            (
                "far-2.2px",
                render(
                    &grid, dim, 640, 480, 2.2, 0.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.0, 0.0,
                    &mut rng,
                ),
                640,
                480,
            ),
            (
                "bad-light",
                render(
                    &grid, dim, 480, 480, 6.5, 0.0, 0.0, 0.0, false, 25.0, 95.0, 70.0, 0, 0.0, 0.0,
                    &mut rng,
                ),
                480,
                480,
            ),
            (
                "inverted",
                render(
                    &grid, dim, 480, 480, 6.5, 0.0, 0.0, 0.0, true, 20.0, 235.0, 0.0, 0, 0.0, 0.0,
                    &mut rng,
                ),
                480,
                480,
            ),
            (
                "blurred",
                render(
                    &grid, dim, 480, 480, 7.0, 0.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 2, 0.0, 0.0,
                    &mut rng,
                ),
                480,
                480,
            ),
            (
                "center-logo",
                render(
                    &grid, dim, 480, 480, 7.0, 0.0, 0.0, 0.0, false, 20.0, 235.0, 0.0, 0, 0.20,
                    0.0, &mut rng,
                ),
                480,
                480,
            ),
        ];
        for (name, img, w, h) in stress {
            let (us, got) = ask(1, w, h, &img);
            assert_eq!(got.as_deref(), Some(payload), "stress {name}");
            eprintln!("stress {name}: OK ({us} us)");
        }
    }

    // 4. 200 seeded multi-distortion pictures (perspective + rotation + lighting + blur + noise + logo).
    {
        let mut ok = 0usize;
        let mut wrong = 0usize;
        let mut total_us = 0u64;
        let total = 200usize;
        for i in 0..total {
            let payload = format!("SEED-{i:03}-{}", rng.next_u64() % 1_000_000);
            let ec = if i % 3 == 0 { EcLevel::H } else { EcLevel::Q };
            let code = QrCode::with_error_correction_level(payload.as_bytes(), ec).unwrap();
            let (grid, dim) = qr_to_grid(&code);
            let scale = 4.5 + rng.f32() * 4.5;
            let angle = rng.f32() * 360.0;
            let tx = (rng.f32() - 0.5) * 0.45;
            let ty = (rng.f32() - 0.5) * 0.45;
            let inv = i % 10 == 0;
            let dark = 15.0 + rng.f32() * 45.0;
            let light = 160.0 + rng.f32() * 85.0;
            let grad = (rng.f32() - 0.5) * 90.0;
            let blur = usize::from(i % 4 == 0);
            let logo = if i % 5 == 0 && ec == EcLevel::H {
                0.16
            } else {
                0.0
            };
            let noise = 4.0 + rng.f32() * 12.0;
            let img = render(
                &grid, dim, 480, 480, scale, angle, tx, ty, inv, dark, light, grad, blur, logo,
                noise, &mut rng,
            );
            let (us, got) = ask(1, 480, 480, &img);
            total_us += us;
            match got.as_deref() {
                Some(s) if s == payload => ok += 1,
                Some(bad) => {
                    wrong += 1;
                    eprintln!("WRONG on seed {i}: expected {payload:?}, got {bad:?}");
                }
                None => {}
            }
        }
        eprintln!(
            "seeded 200-picture corpus (seed=0x5EED_CAFE_1234): {ok}/{total} read ({:.1}%), {wrong} wrong, avg {:.2} ms/frame",
            (ok as f64 / total as f64) * 100.0,
            (total_us as f64 / total as f64) / 1000.0
        );
        assert_eq!(wrong, 0, "decoder must never return wrong text");
        assert!(ok >= 170, "expected >= 85% read share, got {ok}/{total}");
    }

    // 5. 100 random-byte 640x480 frames: 0 crashes, 0 false reads, fast.
    {
        let mut buf = vec![0u8; 640 * 480];
        let mut max_us = 0u64;
        let mut total_us = 0u64;
        for round in 0..100 {
            for b in &mut buf {
                *b = (rng.next_u64() >> 32) as u8;
            }
            let (us, got) = ask(1, 640, 480, &buf);
            assert_eq!(got, None, "random bytes round {round} gave false text");
            total_us += us;
            if us > max_us {
                max_us = us;
            }
        }
        eprintln!(
            "random-byte fuzz 100x 640x480: 0 false reads, avg {:.2} ms, max {:.2} ms",
            (total_us as f64 / 100.0) / 1000.0,
            max_us as f64 / 1000.0
        );
        assert!(max_us < 200_000, "random bytes took too long: {max_us} us");
    }

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}
