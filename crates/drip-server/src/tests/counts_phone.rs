use super::*;

#[test]
#[ignore = "needs the emulator with the repository's demo and tests installed"]
fn emulator_posts_counts_to_the_release_server() {
    let r = real("counts-android", |s| s.log = Log::Off);
    r.add();
    assert_eq!(r.send(&r.dev.release(&r.state(), 1, 1)).0, 200);
    let adb = |args: &[&str]| {
        std::process::Command::new("adb")
            .args(["-s", "emulator-5554"])
            .args(args)
            .output()
            .unwrap()
    };
    let port = r.running.address.port().to_string();
    let tcp = format!("tcp:{port}");
    assert!(
        adb(&["reverse", "--no-rebind", &tcp, &tcp])
            .status
            .success()
    );
    let out = adb(&[
        "shell",
        "am",
        "instrument",
        "-w",
        "-e",
        "only",
        "counts-loopback",
        "-e",
        "countsPort",
        &port,
        "drip.test/.Runner",
    ]);
    assert!(adb(&["reverse", "--remove", &tcp]).status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 tests, 0 failed"),
        "{text}"
    );
    let (status, text) = r.text("GET /api/in.example/counts", &r.owner(), b"");
    assert_eq!(status, 200);
    assert!(
        text.contains("1 of 1 starts over the warning, 1 stopped, 1 lowered"),
        "{text}"
    );
    assert!(text.contains("Memory 3:7"));
    assert!(text.contains("no phone ids"));
}
