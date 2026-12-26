use super::*;

#[test]
fn anonymous_writes_are_bounded_and_reading_needs_permission() {
    let r = real("counts", |_| {});
    let post = |body: &[u8]| r.ask("POST /in.example/counts", "", body).0;
    let body=b"drip counts 1\nmsg 0000000000000000\napp in.example\nrelease 1\nday 2020-01-01\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n";
    assert_eq!(post(body), 404);
    r.add();
    assert_eq!(post(body), 404);
    assert_eq!(r.send(&r.dev.release(&r.state(), 1, 1)).0, 200);
    assert_eq!(post(body), 200);
    assert_eq!(post(body), 200);
    assert_eq!(post(&[0; 4097]), 413);
    assert_eq!(post(b"bad"), 400);
    assert_eq!(r.ask("GET /api/in.example/counts", "", b"").0, 401);
    for auth in [r.key(), r.owner()] {
        let (status, text) = r.text("GET /api/in.example/counts", &auth, b"");
        assert_eq!(status, 200);
        assert!(text.contains("1 starts"));
        assert!(!text.contains("0000000000000000"));
    }
}
