use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row, Value as VmValue};
use drip_code::views::Hears;
use drip_compiler::{Built, GAVE, Source, Stopped, build_exports, check_and_make};
use drip_embed::{Module, PoolConfig, Runtime};
use drip_vm::{Limits, Vm};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct PureEngine;
impl Hears for PureEngine {}
impl Engine for PureEngine {
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

fn run_maker(built: &Built, start: &str) -> Result<Vec<VmValue>, Stopped> {
    let mut vm = Vm::new(
        built.module.clone(),
        Limits {
            steps: 20_000_000,
            depth: 10_000,
            copies: 20_000_000,
            bytes: 1 << 26,
            event: 1 << 20,
        },
    );
    let mut engine = PureEngine;
    if !vm.open(APP, 0, 0, 0, &mut engine) {
        vm.fill(&mut engine);
    }
    let start_id = vm.name(start);
    let gave_id = vm.name(GAVE);
    assert!(vm.begin(1, 1, start_id, 0, vec![]));
    let mut used = 0;
    match Interpreter::run(&mut vm, 1, &mut used, &mut engine) {
        Rest::Ask { effect } if effect == gave_id => Ok(vm.asked(1)),
        other => Err(Stopped {
            why: format!("maker stopped with {other:?}"),
            place: None,
        }),
    }
}

fn compile_ledger() -> Vec<u8> {
    let src = include_str!("../parsers/ledger.drip");
    let srcs = [Source {
        name: "ledger",
        text: src,
        plugin: false,
    }];
    let checked = check_and_make(&srcs, &run_maker);
    let app = checked.app.expect("ledger.drip compiles");
    let id = (0..app.decls.len())
        .find(|&i| app.path(i) == "ledger.parse_csv")
        .unwrap();
    let built = build_exports(&app, &[id]).expect("exports build");
    drip_code::encode(&built.module)
}

async fn post_parse(addr: std::net::SocketAddr, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST /parse HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).await.unwrap();
    let text = String::from_utf8(resp).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    (status, body.to_owned())
}

#[tokio::test]
async fn parses_csv_and_reports_errors_over_http() {
    let bytes = compile_ledger();
    let runtime = Arc::new(Runtime::with_config(
        Module::from_bytes(&bytes).unwrap(),
        PoolConfig {
            threads: 2,
            ..PoolConfig::default()
        },
    ));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, server_axum::app(runtime))
            .await
            .unwrap();
    });

    // Valid CSV -> 200 OK with JSON array of records
    let (status, body) =
        post_parse(addr, "rent, -1200, 2026-12-01\nsalary, 3500, 2026-12-15\n").await;
    assert_eq!(status, 200, "body: {body}");
    assert_eq!(
        body,
        r#"[{"account":"rent","amount":-1200,"day":"2026-12-01"},{"account":"salary","amount":3500,"day":"2026-12-15"}]"#
    );

    // Invalid CSV -> 422 Unprocessable Entity with error message
    let (status, body) = post_parse(addr, "rent, not-a-number, 2026-12-01").await;
    assert_eq!(status, 422, "body: {body}");
    assert!(body.contains("invalid amount"), "body: {body}");

    server.abort();
}
