//! Shaders: compiler validation, AGSL translation, isolation, step limits, zero-overhead, wire encoding, and randomized generation.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Along, Color, Content, ShaderUniform};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
    last_bytes: Vec<u8>,
}

fn window(width: i32, unit: f32, dark: bool, right_to_left: bool) -> Vec<u8> {
    let mut out = vec![9u8];
    for n in [width, 800] {
        out.extend(n.to_le_bytes());
    }
    out.extend(unit.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for n in [0i32; 5] {
        out.extend(n.to_le_bytes());
    }
    out.push(u8::from(dark));
    out.push(1); // less_motion
    out.push(u8::from(right_to_left));
    out.extend(width.min(800).to_le_bytes());
    out
}

fn checked(text: &str) -> Result<drip_compiler::typed::App, String> {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    fn new(text: &str) -> Phone {
        Phone::with(text, &window(400, 1.0, false, false))
    }

    fn with(text: &str, win: &[u8]) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.views.warn_shaders = true;
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, win).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
            last_bytes: Vec::new(),
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.last_bytes = bytes;
    }

    fn send(&mut self, bytes: &[u8]) {
        self.live.deliver(&mut self.said, bytes).unwrap();
        self.draw();
    }
}

#[test]
fn box_look_and_canvas_shaders_wire_and_dark_mode() {
    let text = r#"
fn shimmer(u: num, v: num, t: num, base: Rgb, glow: Rgb, boost: int = 1, active: bool = true) -> Rgb {
  let wave = smoothstep(0.0, 0.25, 0.25 - abs(u - t))
  let k = if active { wave * (boost * 0.5) } else { 0.0 }
  return blend(base, glow, clamp(k, 0.0, 1.0))
}

look card.loading {
  fill: shader(shimmer, t: over(1200ms, repeat: true), base: .card, glow: .accent, else: .card)
}

screen Home() {
  column(width: .fill, height: .fill) {
    card(.loading, width: 200, height: 80) {
      text("Loading")
    }
    canvas("Ring", width: 100, height: 100) { w, h =>
      [
        rect(0, 0, w, h, fill: shader(shimmer, t: 0.5, base: .card, glow: .accent, else: .card)),
        arc(w / 2, h / 2, 40, from: -90, by: 270,
            line: shader(shimmer, t: over(1400ms, repeat: true), base: .accent, glow: .on_accent, else: .accent),
            stroke: 8, round: true),
      ]
    }
  }
}
fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(text);
    let screen = &phone.window.screen;
    assert_eq!(screen.shaders.len(), 1, "one compiled shader program");
    assert!(screen.shaders_dev, "warn_shaders propagates as developing");
    let agsl = &screen.shaders[0];
    // Synthetic names only: no app identifier leaks into AGSL.
    for leaked in ["shimmer", "wave", "boost", "active", "base", "glow"] {
        assert!(
            !agsl.contains(leaked),
            "leaked identifier `{leaked}` in AGSL:\n{agsl}"
        );
    }
    assert!(
        !agsl.contains("uniform shader"),
        "never emit uniform shader"
    );
    assert!(agsl.contains("uniform float2 _sz;"));
    assert!(agsl.contains("uniform float2 _org;"));
    assert!(agsl.contains("uniform float _unit;"));
    assert!(agsl.contains("uniform float _rtl;"));
    assert!(agsl.contains("half4 main(float2 _p)"));

    // All three paints reference program 0 and keep theme colors symbolic (`Color::Named`).
    assert_eq!(screen.paints.len(), 3);
    for paint in &screen.paints {
        assert_eq!(paint.program, 0);
        assert!(matches!(paint.fallback, Color::Named(_)));
        assert_eq!(paint.uniforms.len(), 5);
        assert!(matches!(
            paint.uniforms[1],
            ShaderUniform::Color(Color::Named(_))
        ));
        assert!(matches!(
            paint.uniforms[2],
            ShaderUniform::Color(Color::Named(_))
        ));
        assert!(matches!(paint.uniforms[3], ShaderUniform::Int(1)));
        assert!(matches!(paint.uniforms[4], ShaderUniform::Float(f) if (f - 1.0).abs() < 1e-6));
    }
    // First paint has a repeating time track.
    assert!(matches!(
        &screen.paints[0].uniforms[0],
        ShaderUniform::Track(t) if matches!(t.along, Along::Time(_)) && t.again
    ));
    // Canvas has two shapes with Color::Shader fills/lines.
    let shapes = screen
        .nodes
        .values()
        .find_map(|n| match &n.content {
            Some(Content::Canvas(s)) => Some(s),
            _ => None,
        })
        .expect("canvas");
    assert_eq!(shapes.len(), 2);
    assert!(matches!(shapes[0].fill, Color::Shader(_)));
    assert!(matches!(shapes[1].line, Color::Shader(_)));

    // Dark mode updates the color table while keeping paints symbolic without running scripts.
    let light_colors = screen.colors.clone();
    let drawn_before = phone.live.views.drawn;
    phone.send(&window(400, 1.0, true, false));
    assert_eq!(
        phone.live.views.drawn, drawn_before,
        "dark mode runs no views"
    );
    assert_ne!(phone.window.screen.colors, light_colors);
}

#[test]
fn scroll_and_drag_tracks_resolve_in_shader_uniforms() {
    let text = r#"
fn tint(u: num, p: num) -> Color {
  return rgb(clamp(u * p, 0.0, 1.0), 0.2, 0.5)
}

screen Home() {
  let sc = scrolled()
  scroll(scroll: sc, width: .fill, height: .fill) {
    column(width: .fill) {
      box(
        width: .fill
        height: 120
        fill: shader(tint, p: sc.follow([0: 0, 200: 1]), else: .card)
      ) { text("Banner") }
      space(1200)
    }
  }
}
fn main() { open(Home()) }
"#;
    let phone = Phone::new(text);
    let screen = &phone.window.screen;
    assert_eq!(screen.shaders.len(), 1);
    assert_eq!(screen.paints.len(), 1);
    match &screen.paints[0].uniforms[0] {
        ShaderUniform::Track(t) => match t.along {
            Along::Scroll(id) => {
                assert_eq!(screen.nodes[&id].part, 6, "points to scroll node");
            }
            other => panic!("expected Along::Scroll, got {other:?}"),
        },
        other => panic!("expected Track uniform, got {other:?}"),
    }

    let unused = text
        .replace("scroll: sc, ", "")
        .replace("0: 0, 200: 1", "-200: 0, 200: 1");
    let phone = Phone::new(&unused);
    assert_eq!(
        phone.window.screen.paints[0].uniforms[0],
        ShaderUniform::Float(0.5)
    );
}

#[test]
fn an_event_of_a_plugin_is_a_number_of_a_shader() {
    let text = r#"
effect Pulse { on beat: num }
fn tint(u: num, p: num) -> Color { return rgb(clamp(u * p, 0.0, 1.0), 0.2, 0.5) }
screen Home() {
  box(height: 74, fill: shader(tint, p: Pulse.beat.follow([0: 0, 90: 1]), else: .card)) { text("Bar") }
}
fn main() { open(Home()) }
"#;
    let phone = Phone::new(text);
    match &phone.window.screen.paints[0].uniforms[0] {
        ShaderUniform::Track(t) => {
            assert_eq!(t.along, Along::Event(0));
            assert_eq!(t.points, [[0.0, 0.0], [90.0, 1.0]]);
        }
        other => panic!("expected Track uniform, got {other:?}"),
    }
}

/// A bar can glow less while it goes away, as it can fade.
#[test]
fn a_slip_is_a_number_of_a_shader() {
    let text = r#"
fn tint(u: num, p: num) -> Color { return rgb(clamp(u * p, 0.0, 1.0), 0.2, 0.5) }
screen Home() {
  let away = slip(74)
  scroll(height: 300) { space(1200) }
  box(width: .fill, height: 74, fill: shader(tint, p: away.follow([0: 1, 74: 0]), else: .card)) { text("Bar") }
}
fn main() { open(Home()) }
"#;
    let phone = Phone::new(text);
    let screen = &phone.window.screen;
    let ShaderUniform::Track(track) = &screen.paints[0].uniforms[0] else {
        panic!("{:?}", screen.paints[0]);
    };
    let Along::Slip(id) = track.along else {
        panic!("{:?}", track.along);
    };
    assert!(screen.nodes[&id].slip > 0.0);
    assert_eq!(track.points.last(), Some(&[screen.nodes[&id].slip, 0.0]));
}

#[test]
fn app_without_shaders_has_zero_shader_bytes_and_no_start() {
    let text = r#"
screen Home() {
  column(width: .fill, height: .fill, pad: 16) {
    card(fill: .card) { text("Plain app") }
  }
}
fn main() { open(Home()) }
"#;
    let app = checked(text).unwrap();
    assert!(app.shaders.is_empty());
    let main = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = build_to_run(&app, &[main]).unwrap();
    assert!(
        !built.module.starts.iter().any(|s| s.name == "once"),
        "apps without shaders must not emit a `once` start"
    );
    let phone = Phone::new(text);
    assert!(phone.window.screen.shaders.is_empty());
    assert!(phone.window.screen.paints.is_empty());
}

#[test]
fn helper_functions_loops_and_color_math() {
    let text = r#"
fn ring_weight(dx: num, dy: num, radius: num) -> num {
  let d = sqrt(dx * dx + dy * dy)
  return 1.0 - smoothstep(0.0, radius, ln(abs(d - radius) + 1.0) / 2.0)
}

fn rings(x: num, y: num, u: num, v: num, width: num, height: num, base: Rgb) -> Rgb {
  var acc = 0.0
  for i in 1..5 {
    let r = i * 0.1
    acc = acc + ring_weight(u - 0.5, v - 0.5, r)
  }
  let a = atan2(y - height / 2.0, x - width / 2.0)
  let c = rgba(
    clamp(red(base) + fract(a), 0.0, 1.0),
    green(base),
    blue(base),
    clamp(alpha(base) * clamp(acc, 0.2, 1.0), 0.0, 1.0)
  )
  return with_alpha(c, 0.9)
}

screen Home() {
  box(width: 100, height: 100, fill: shader(rings, base: #336699, else: #336699)) { }
}
fn main() { open(Home()) }
"#;
    let phone = Phone::new(text);
    assert_eq!(phone.window.screen.shaders.len(), 1);
    let agsl = &phone.window.screen.shaders[0];
    assert!(agsl.contains("for (int _t"));
    assert!(agsl.contains("_sqrt("));
    assert!(agsl.contains("_ln("));
    assert!(agsl.contains("_atan2("));
    assert!(agsl.contains("_smooth("));
    assert!(!agsl.contains("ring_weight"));
    assert!(!agsl.contains("rings"));
}

#[test]
fn rejects_forbidden_constructs() {
    let cases = [
        (
            "missing else",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
screen H() { box(fill: shader(s)) { } }
"#,
            "else",
        ),
        (
            "passing auto coordinate",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
screen H() { box(fill: shader(s, u: 0.5, else: .card)) { } }
"#,
            "per pixel",
        ),
        (
            "private uniform passed",
            r#"
fn s(u: num, k: num) -> Color { rgb(u * k, 0.0, 0.0) }
screen H(secret: private num) { box(fill: shader(s, k: secret, else: .card)) { } }
"#,
            "private",
        ),
        (
            "private fallback",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
screen H(secret: private Color) { box(fill: shader(s, else: secret)) { } }
"#,
            "private",
        ),
        (
            "wrong return type",
            r#"
fn s(u: num) -> num { u }
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "Color",
        ),
        (
            "unsupported text param",
            r#"
fn s(u: num, name: text) -> Color { rgb(u, 0.0, 0.0) }
screen H() { box(fill: shader(s, name: "a", else: .card)) { } }
"#,
            "support",
        ),
        (
            "while loop",
            r#"
fn s(u: num) -> Color {
  var x = u
  while x < 1.0 { x = x + 0.1 }
  return rgb(x, 0.0, 0.0)
}
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "while",
        ),
        (
            "loop over 64 iterations",
            r#"
fn s(u: num) -> Color {
  var acc = 0.0
  for i in 0..65 { acc = acc + 0.01 }
  return rgb(acc, u, 0.0)
}
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "64",
        ),
        (
            "non-constant loop bound",
            r#"
fn s(u: num, n: int) -> Color {
  var acc = 0.0
  for i in 0..n { acc = acc + 0.1 }
  return rgb(acc, u, 0.0)
}
screen H() { box(fill: shader(s, n: 4, else: .card)) { } }
"#,
            "constant",
        ),
        (
            "direct recursion",
            r#"
fn s(u: num) -> Color {
  if u > 0.5 { return s(u - 0.5) }
  return rgb(u, 0.0, 0.0)
}
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "calls itself",
        ),
        (
            "mutual recursion",
            r#"
fn a(x: num) -> num { if x > 0.0 { return b(x - 1.0) }  return x }
fn b(x: num) -> num { if x > 0.0 { return a(x - 1.0) }  return x }
fn s(u: num) -> Color { rgb(a(u), 0.0, 0.0) }
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "calls itself",
        ),
        (
            "step limit exceeded",
            r#"
fn s(u: num) -> Color {
  var acc = u
  for i in 0..64 {
    acc = sin(acc) + cos(acc) + sqrt(abs(acc))
  }
  return rgb(acc, 0.0, 0.0)
}
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "512",
        ),
        (
            "reads state",
            r#"
state counter = 1.0
fn s(u: num) -> Color { rgb(u * counter, 0.0, 0.0) }
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "state",
        ),
        (
            "uses list",
            r#"
fn s(u: num) -> Color {
  let xs = [1.0, 2.0]
  return rgb(u + xs[0], 0.0, 0.0)
}
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "support",
        ),
        (
            "shader on text fill",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
screen H() { text("hi", fill: shader(s, else: .card)) }
"#,
            "can't use a shader",
        ),
        (
            "shader on look text fill",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
look text.bad { fill: shader(s, else: .card) }
screen H() { text("hi", .bad) }
"#,
            "can't use a shader",
        ),
        (
            "shader on ink rejected",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
screen H() { text("hi", ink: shader(s, else: .ink)) }
"#,
            "Color",
        ),
        (
            "shader on theme colors rejected",
            r#"
fn s(u: num) -> Color { rgb(u, 0.0, 0.0) }
theme Bad { colors { accent: shader(s, else: #112233) } }
screen H() { text("hi") }
"#,
            "Color",
        ),
        (
            "canvas gradient on box fill rejected",
            r#"
screen H() { box(fill: gradient(0, 0, 100, 100, [.accent, .card])) { } }
"#,
            "not a canvas gradient",
        ),
        (
            "canvas gradient on look fill rejected",
            r#"
look box.bad { fill: gradient_around(50, 50, 40, [.accent, .card]) }
screen H() { box(.bad) { } }
"#,
            "not a canvas gradient",
        ),
        (
            "canvas gradient enum on look fill rejected",
            r#"
look box.bad { fill: Brush.Sweep(50, 50, 0, 180, [.accent, .card], nil) }
screen H() { box(.bad) { } }
"#,
            "not a canvas gradient",
        ),
        (
            "manual Brush.Shader rejected",
            r#"
screen H() { box(fill: Brush.Shader("0\n0")) { } }
"#,
            "Brush.Shader",
        ),
        (
            "manual dot .Shader rejected",
            r#"
screen H() { box(fill: .Shader("0\n0")) { } }
"#,
            "Brush.Shader",
        ),
        (
            "over 32 shader uniforms rejected",
            r#"
fn too_many(
  u: num,
  a0: num = 0, a1: num = 0, a2: num = 0, a3: num = 0, a4: num = 0, a5: num = 0, a6: num = 0, a7: num = 0,
  a8: num = 0, a9: num = 0, a10: num = 0, a11: num = 0, a12: num = 0, a13: num = 0, a14: num = 0, a15: num = 0,
  a16: num = 0, a17: num = 0, a18: num = 0, a19: num = 0, a20: num = 0, a21: num = 0, a22: num = 0, a23: num = 0,
  a24: num = 0, a25: num = 0, a26: num = 0, a27: num = 0, a28: num = 0, a29: num = 0, a30: num = 0, a31: num = 0,
  a32: num = 0
) -> Color {
  rgb(u + a0 + a32, 0.0, 0.0)
}
screen H() { box(fill: shader(too_many, else: .card)) { } }
"#,
            "32",
        ),
        (
            "helper depth over 8",
            r#"
fn h9(x: num) -> num { x }
fn h8(x: num) -> num { h9(x) }
fn h7(x: num) -> num { h8(x) }
fn h6(x: num) -> num { h7(x) }
fn h5(x: num) -> num { h6(x) }
fn h4(x: num) -> num { h5(x) }
fn h3(x: num) -> num { h4(x) }
fn h2(x: num) -> num { h3(x) }
fn h1(x: num) -> num { h2(x) }
fn s(u: num) -> Color { rgb(h1(u), 0.0, 0.0) }
screen H() { box(fill: shader(s, else: .card)) { } }
"#,
            "deep",
        ),
    ];

    for (label, code, expected) in cases {
        let err = checked(code)
            .err()
            .unwrap_or_else(|| panic!("case `{label}` should have failed to check:\n{code}"));
        assert!(
            err.to_lowercase().contains(&expected.to_lowercase()),
            "case `{label}` error did not mention `{expected}`:\n{err}"
        );
    }
}

#[test]
fn odd_numbers_in_interpreter_and_shader_do_not_crash() {
    let text = r#"
fn odd(u: num, v: num) -> Rgb {
  let inf = 1.0 / 0.0
  let nan = 0.0 / 0.0
  let huge = 10000000000000000000.0 * 10000000000000000000.0
  let neg_sqrt = sqrt(-1.0)
  let neg_ln = ln(-1.0)
  let zero_atan = atan2(0.0, 0.0)
  let inv_clamp = clamp(u, 0.8, 0.2)
  let inv_smooth = smoothstep(0.8, 0.2, v)
  let a = if nan == nan { 1.0 } else { 0.0 }
  return rgba(inv_clamp + neg_sqrt + neg_ln + a, inv_smooth + zero_atan, clamp(inf / huge, 0.0, 1.0), 1.0)
}

fn odd_int(u: num) -> Color {
  let z = div(10, 0) + (10 % 0)
  return rgba(u, 0.0, 0.0, 1.0 + z)
}

screen Home() {
  let c = odd(0.5, 0.5)
  column {
    box(width: 100, height: 100, fill: shader(odd, else: c)) {
      text("r={red(c)} a={alpha(c)}")
    }
    box(width: 20, height: 20, fill: shader(odd_int, else: c)) { }
  }
}
fn main() { open(Home()) }
"#;
    let phone = Phone::new(text);
    assert_eq!(phone.window.screen.shaders.len(), 2);
    let shown = phone
        .window
        .parts()
        .into_iter()
        .filter_map(|p| p.text.map(|(_, t)| t))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        shown.contains("a=1"),
        "expected valid color output, got {shown}"
    );
}

#[test]
fn demo_shaders_drip_checks_and_builds_cleanly() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../android/demo/shaders.drip");
    let text = std::fs::read_to_string(&path).expect("android/demo/shaders.drip exists");
    let phone = Phone::new(&text);
    assert_eq!(
        phone.window.screen.shaders.len(),
        3,
        "soft_backdrop, shimmer, glow_ring"
    );
    assert!(phone.window.screen.paints.len() >= 3);
}

#[test]
fn many_random_shaders_translate_cleanly_without_leaking_names() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut source = String::new();
    let mut names = Vec::new();
    for i in 0..120 {
        let secret_fn = format!("secret_fn_{i}");
        let secret_var = format!("secret_var_{i}");
        let secret_param = format!("secret_param_{i}");
        let use_loop = next() % 3 == 0;
        let use_if = next() % 2 == 0;
        let op = match next() % 6 {
            0 => "sin(u * 6.28 + t)",
            1 => "cos(v * 6.28 - t)",
            2 => "sqrt(abs(u - v))",
            3 => "atan2(v - 0.5, u - 0.5) * 0.15 + 0.5",
            4 => "smoothstep(0.1, 0.9, fract(u + v + t))",
            _ => "mix(u, v, clamp(t, 0.0, 1.0))",
        };
        let body_loop = if use_loop {
            let n = 1 + (next() % 6);
            format!(
                "  for k in 0..{n} {{\n    {secret_var} = mix({secret_var}, fract(u * (k + 1) + t), 0.25)\n  }}\n"
            )
        } else {
            String::new()
        };
        let body_if = if use_if {
            format!(
                "  if {secret_var} > 0.5 {{\n    {secret_var} = 1.0 - {secret_var}\n  }} else {{\n    {secret_var} = {secret_var} * 0.8 + 0.1\n  }}\n"
            )
        } else {
            String::new()
        };
        source.push_str(&format!(
            "fn {secret_fn}(x: num, y: num, u: num, v: num, width: num, height: num, t: num, {secret_param}: Rgb) -> Rgb {{\n\
             \x20 var {secret_var} = {op}\n\
             {body_loop}{body_if}\
             \x20 let q = clamp({secret_var} + (x + y) / max(width + height, 1.0) * 0.1, 0.0, 1.0)\n\
             \x20 return blend({secret_param}, rgba(q, 1.0 - q, fract(q * 2.0), 1.0), 0.5)\n\
             }}\n"
        ));
        names.push((secret_fn, secret_var, secret_param));
    }

    source.push_str("screen Home() {\n  column {\n");
    for (i, (fname, _, pname)) in names.iter().enumerate() {
        let tval = (i as f64) / 120.0;
        source.push_str(&format!(
            "    box(width: 4, height: 4, fill: shader({fname}, t: {tval:.4}, {pname}: #224466, else: #224466)) {{ }}\n"
        ));
    }
    source.push_str("  }\n}\nfn main() { open(Home()) }\n");

    let app = checked(&source).unwrap_or_else(|e| panic!("random shaders failed check:\n{e}"));
    assert_eq!(app.shaders.len(), 120);
    for agsl in app.shaders.values() {
        assert!(!agsl.contains("secret_fn_"), "leaked fn name");
        assert!(!agsl.contains("secret_var_"), "leaked var name");
        assert!(!agsl.contains("secret_param_"), "leaked param name");
        assert!(agsl.contains("half4 main(float2 _p)"));
    }
}

#[test]
fn dynamic_brush_on_look_fill_and_mixed_canvas_gradient_and_shader() {
    let source = r#"
fn wave(u: num, c: Rgb) -> Rgb {
  blend(c, #FFFFFF, u * 0.5)
}

screen Home(shaded: bool) {
  let box_brush: Brush = if shaded {
    shader(wave, c: .accent, else: .card)
  } else {
    .card
  }
  column(width: .fill, height: .fill) {
    box(width: 100, height: 60, fill: box_brush) { }
    canvas("mix", width: 120, height: 60) { w, h =>
      [
        rect(0, 0, w / 2, h, fill: gradient(0, 0, w / 2, h, [.accent, .card])),
        rect(w / 2, 0, w / 2, h,
             fill: shader(wave, c: .accent, else: .card),
             line: shader(wave, c: .ink, else: .ink),
             stroke: 2,
             dash: [6, 3]),
      ]
    }
  }
}

fn main() { open(Home(true)) }
"#;
    let phone = Phone::new(source);
    let screen = &phone.window.screen;
    assert_eq!(screen.shaders.len(), 1);
    assert!(!screen.paints.is_empty());
    let has_box_shader = screen
        .nodes
        .values()
        .any(|n| matches!(n.look.fill, Color::Shader(_)));
    assert!(
        has_box_shader,
        "dynamic Brush on Look.fill should resolve to Color::Shader"
    );
    let has_mixed_canvas = screen.nodes.values().any(|n| {
        if let Some(Content::Canvas(shapes)) = &n.content {
            shapes.len() == 2
                && !matches!(shapes[0].fill_gradient, drip_engine::layout::Gradient::None)
                && matches!(shapes[1].fill, Color::Shader(_))
                && matches!(shapes[1].line, Color::Shader(_))
                && !shapes[1].dash.0.is_empty()
        } else {
            false
        }
    });
    assert!(
        has_mixed_canvas,
        "canvas should mix gradient figure with dashed shader figure"
    );
}

#[test]
fn rtl_drag_empty_and_huge_shader_tracks_normalize_cleanly() {
    let source = r#"
fn wave(u: num, a: num, b: num, c: num) -> Color {
  rgb(clamp(u + a + b + c, 0.0, 1.0), 0.2, 0.4)
}

behavior Slide() {
  let d = drag(.Across)
  action("Slide") { }
  look {
    fill: shader(
      wave
      a: d.follow([0: 0.0, 100: 1.0])
      b: steps(200ms, [:])
      c: d.follow([0: 0.0, 1000000000: 1000000000.0])
      else: .card
    )
  }
}

screen Home() {
  box(width: 200, height: 100) { Slide() }
}

fn main() { open(Home()) }
"#;
    // RTL flips FingerAcross places by -1; normalize_points must sort and clamp within FAR.
    let phone = Phone::with(source, &window(400, 2.0, false, true));
    let screen = &phone.window.screen;
    assert_eq!(screen.paints.len(), 1);
    let paint = &screen.paints[0];
    // Uniform 0 (`a`): RTL FingerAcross [-200.0, 1.0], [0.0, 0.0] sorted ascending!
    match &paint.uniforms[0] {
        ShaderUniform::Track(t) => {
            assert!(matches!(t.along, Along::FingerAcross(_)));
            assert_eq!(t.points.len(), 2);
            assert!(t.points[0][0] <= t.points[1][0], "points sorted ascending");
            assert!((t.points[0][0] - (-200.0)).abs() < 1e-3);
            assert!((t.points[0][1] - 1.0).abs() < 1e-3);
            assert!((t.points[1][0] - 0.0).abs() < 1e-3);
        }
        other => panic!("expected FingerAcross track, got {other:?}"),
    }
    // Uniform 1 (`b`): empty time track collapses to Float(0.0) instead of failing wire reader.
    assert!(matches!(paint.uniforms[1], ShaderUniform::Float(f) if f == 0.0));
    // Uniform 2 (`c`): 1e9 clamped to FAR and sorted ascending.
    match &paint.uniforms[2] {
        ShaderUniform::Track(t) => {
            assert_eq!(t.points.len(), 2);
            assert!(t.points[0][0] <= t.points[1][0]);
            for pt in &t.points {
                assert!(pt[0].abs() <= (1 << 29) as f32);
                assert!(pt[1].abs() <= (1 << 29) as f32);
            }
        }
        other => panic!("expected clamped track, got {other:?}"),
    }
}

#[test]
fn translucent_theme_colors_keep_alpha_in_table_with_and_bars() {
    let source = r#"
theme Glass {
  colors {
    page: #FFFFFF
    card: rgba(1.0, 0.0, 0.0, 0.5)
    ink: #111111
    accent: #2244CC
    on_accent: #FFFFFF
    hint: #666666
    line: #DDDDDD
    good: #15803D
    bad: #DC2626
  }
  dark {
    page: #101010
    card: rgba(0.0, 0.0, 1.0, 0.25)
    ink: #F1F5F9
  }
  space { small: 8  medium: 16  large: 24 }
  corners { card: 12  button: 8 }
  fonts { body: font("Sans", 15)  title: font("Sans", 20)  small: font("Sans", 13) }
}

state swapped = false

screen Home() {
  let active = if swapped {
    Glass.with(colors: ["card": with_alpha(#00FF00, 0.25)])
  } else {
    Glass
  }
  themed(active) {
    column(width: .fill, height: .fill) {
      // Translucent black (10% alpha) over white page should still count as a light bar.
      box(width: .fill, height: 60, fill: rgba(0.0, 0.0, 0.0, 0.1)) { }
      box(width: 100, height: 60, fill: .card) {
        button("Swap") { swapped = true }
      }
    }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(source);
    let screen = &phone.window.screen;
    // Theme `card: rgba(1, 0, 0, 0.5)` must keep alpha ~128 (0x80FF0000), not 0xFFFF0000.
    assert!(
        screen.colors.iter().any(|&c| {
            let a = c >> 24;
            (c & 0x00ff_ffff) == 0x00ff_0000 && (127..=128).contains(&a)
        }),
        "expected ~50% alpha red in color table, got: {:08x?}",
        screen.colors
    );
    // Translucent 10% black bar over white page -> light status bar.
    assert_eq!(screen.light, Some(true));

    // Switch to dark mode -> dark `card` has ~25% alpha blue (0x400000FF).
    phone.send(&window(400, 1.0, true, false));
    assert!(
        phone.window.screen.colors.iter().any(|&c| {
            let a = c >> 24;
            (c & 0x00ff_ffff) == 0x0000_00ff && (63..=64).contains(&a)
        }),
        "expected ~25% alpha blue in dark color table, got: {:08x?}",
        phone.window.screen.colors
    );

    // Tap "Swap" to apply `Theme.with(colors: ["card": with_alpha(#00FF00, 0.25)])`.
    phone.send(&window(400, 1.0, false, false));
    let tap = phone
        .window
        .press("Swap", "", |node| phone.live.views.parent(node))
        .expect("Swap button");
    phone.send(&tap);
    assert!(
        phone.window.screen.colors.iter().any(|&c| {
            let a = c >> 24;
            (c & 0x00ff_ffff) == 0x0000_ff00 && (63..=64).contains(&a)
        }),
        "expected ~25% alpha green from Theme.with, got: {:08x?}",
        phone.window.screen.colors
    );
}

#[test]
fn ota_update_rebuilds_unchanged_shader_box_and_canvas_same_frame() {
    let v1 = r#"
fn s_box(u: num, a: Rgb) -> Rgb { blend(a, #FFFFFF, u * 0.5) }
fn s_ring(u: num, b: Rgb) -> Rgb { blend(b, #000000, u * 0.5) }

view Card(title: text) {
  box(width: 120, height: 60, fill: shader(s_box, a: .accent, else: .card)) {
    text(title)
  }
}

view Ring(n: int) {
  canvas("ring", width: 80, height: 80) { w, h =>
    [circle(w / 2, h / 2, 30, line: shader(s_ring, b: .accent, else: .accent), stroke: 4)]
  }
}

screen Home() {
  column(width: .fill, height: .fill) {
    Card("Keep")
    Ring(1)
  }
}

fn main() { open(Home()) }
"#;
    // v2 shifts shader order (adds s_extra first) and updates shader bodies; Card("Keep") and Ring(1) keep identical inputs.
    let v2 = r#"
fn s_extra(u: num) -> Rgb { rgb(0.1, u, 0.9) }
fn s_box(u: num, a: Rgb) -> Rgb { blend(a, #112233, u * 0.25) }
fn s_ring(u: num, b: Rgb) -> Rgb { blend(b, #445566, u * 0.75) }

view Card(title: text) {
  box(width: 120, height: 60, fill: shader(s_box, a: .accent, else: .card)) {
    text(title)
  }
}

view Ring(n: int) {
  canvas("ring", width: 80, height: 80) { w, h =>
    [
      rect(0, 0, w, h, fill: shader(s_extra, else: .card)),
      circle(w / 2, h / 2, 30, line: shader(s_ring, b: .accent, else: .accent), stroke: 4),
    ]
  }
}

screen Home() {
  column(width: .fill, height: .fill) {
    Card("Keep")
    Ring(1)
  }
}

fn main() { open(Home()) }
"#;
    // v3 removes all shaders completely.
    let v3 = r#"
view Card(title: text) {
  box(width: 120, height: 60, fill: .card) {
    text(title)
  }
}

view Ring(n: int) {
  canvas("ring", width: 80, height: 80) { w, h =>
    [circle(w / 2, h / 2, 30, line: .accent, stroke: 4)]
  }
}

screen Home() {
  column(width: .fill, height: .fill) {
    Card("Keep")
    Ring(1)
  }
}

fn main() { open(Home()) }
"#;
    let build = |src: &str| {
        let app = checked(src).unwrap_or_else(|e| panic!("{e}"));
        let main = app.decls.iter().position(|d| d.name == "main").unwrap();
        build_to_run(&app, &[main]).unwrap().module
    };
    let assert_all_refs_valid = |screen: &drip_engine::layout::Screen| {
        let len = screen.paints.len() as u32;
        let slen = screen.shaders.len();
        for p in &screen.paints {
            assert!(
                usize::from(p.program) < slen,
                "paint program {} out of bounds {slen}",
                p.program
            );
        }
        for node in screen.nodes.values() {
            if let Color::Shader(i) = node.look.fill {
                assert!(i < len, "box fill shader {i} out of bounds {len}");
            }
            if let Some(p) = &node.look.pressed
                && let Color::Shader(i) = p.fill
            {
                assert!(i < len, "pressed fill shader {i} out of bounds {len}");
            }
            if let Some(Content::Canvas(shapes)) = &node.content {
                for s in shapes {
                    if let Color::Shader(i) = s.fill {
                        assert!(i < len, "canvas fill shader {i} out of bounds {len}");
                    }
                    if let Color::Shader(i) = s.line {
                        assert!(i < len, "canvas line shader {i} out of bounds {len}");
                    }
                }
            }
        }
    };

    let mut phone = Phone::new(v1);
    assert_eq!(phone.window.screen.shaders.len(), 2);
    assert_eq!(phone.window.screen.paints.len(), 2);
    assert_all_refs_valid(&phone.window.screen);

    // Load v2 (OTA / drip dev) and verify in ONE single frame!
    phone.live.load(&mut phone.said, build(v2), true);
    phone.draw();
    assert_eq!(phone.window.screen.shaders.len(), 3);
    assert_eq!(phone.window.screen.paints.len(), 3);
    assert_all_refs_valid(&phone.window.screen);
    // Both Card box and Ring canvas must still carry valid Color::Shader indices pointing to v2's paints.
    assert!(
        phone
            .window
            .screen
            .nodes
            .values()
            .any(|n| matches!(n.look.fill, Color::Shader(_))),
        "Card box must still have shader in v2"
    );
    assert!(
        phone.window.screen.nodes.values().any(|n| {
            matches!(&n.content, Some(Content::Canvas(shapes))
                if shapes.len() == 2
                && matches!(shapes[0].fill, Color::Shader(_))
                && matches!(shapes[1].line, Color::Shader(_)))
        }),
        "Ring canvas must have v2 shapes with shaders in the same frame"
    );

    // Load v3 (no shaders at all) and verify in ONE single frame that zero old Color::Shader refs remain!
    phone.live.load(&mut phone.said, build(v3), true);
    phone.draw();
    assert!(phone.window.screen.shaders.is_empty());
    assert!(phone.window.screen.paints.is_empty());
    assert_all_refs_valid(&phone.window.screen);
}

#[test]
fn repeated_redraw_keeps_shader_slots_stable_with_no_look_change() {
    let source = r#"
fn s1(u: num, t: num) -> Color { rgb(u, t, 0.2) }
fn s2(u: num, t: num) -> Color { rgb(0.2, t, u) }

look box.dual {
  fill: shader(s1, t: over(1s, repeat: true), else: .card)
  pressed {
    fill: shader(s2, t: over(1s, repeat: true), else: .accent)
  }
}

state n = 0

screen Home() {
  column(width: .fill, height: .fill) {
    box(.dual, width: 120, height: 60) { text("Tap") }
    button("Bump {n}") { n += 1 }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(source);
    let find_dual = |screen: &drip_engine::layout::Screen| -> (u32, Color, Color) {
        screen
            .nodes
            .iter()
            .find_map(|(&id, node)| {
                if let (Color::Shader(_), Some(p)) = (node.look.fill, &node.look.pressed)
                    && matches!(p.fill, Color::Shader(_))
                {
                    Some((id, node.look.fill, p.fill))
                } else {
                    None
                }
            })
            .expect("box with dual shaders")
    };
    let (dual_id, fill_1, pressed_1) = find_dual(&phone.window.screen);
    assert_ne!(fill_1, pressed_1);

    // Trigger redraw via button tap -> box is re-dressed, must keep exact same slots and send no LOOK for it.
    let tap = phone
        .window
        .press("Bump 0", "", |node| phone.live.views.parent(node))
        .expect("Bump button");
    phone.send(&tap);

    let (dual_id_2, fill_2, pressed_2) = find_dual(&phone.window.screen);
    assert_eq!(dual_id_2, dual_id);
    assert_eq!(fill_2, fill_1, "fill slot must not swap on redraw");
    assert_eq!(pressed_2, pressed_1, "pressed slot must not swap on redraw");

    // Second redraw too.
    let tap2 = phone
        .window
        .press("Bump 1", "", |node| phone.live.views.parent(node))
        .expect("Bump button");
    phone.send(&tap2);
    let (_, fill_3, pressed_3) = find_dual(&phone.window.screen);
    assert_eq!(fill_3, fill_1);
    assert_eq!(pressed_3, pressed_1);

    // Pure re-dress (same window) must emit zero wire changes (only the 1-byte version header).
    phone.send(&window(400, 1.0, false, false));
    assert!(
        phone.last_bytes.len() <= 1,
        "two redraws of dual-shader box must send no change, got {} bytes",
        phone.last_bytes.len()
    );
}

#[test]
fn shader_preserves_left_to_right_eval_order_on_mutation() {
    let source = r#"
fn pair(a: num, b: num) -> num { a * 0.5 + b * 0.5 }

fn eval_order(u: num, v: num) -> Rgb {
  // Right-hand `if` expressions emit statements; LHS and earlier args are saved in temporaries first,
  // and `&&`/`||` short-circuit so an early `return` on the RHS does not execute when skipped.
  let skip_and = false && if u >= 0.0 { return #000000 } else { true }
  let skip_or = true || if v >= 0.0 { return #000000 } else { false }
  let r = u + if v > 0.3 { 0.1 } else { 0.0 }
  let g = pair(v, if u > 0.3 { 0.2 } else { 0.0 })
  let b = mix(u, if v > 0.3 { 0.3 } else { 0.0 }, 0.5)
  let a = if !skip_and && skip_or { 0.25 } else { 0.0 }
  return rgba(clamp(r, 0.0, 1.0), clamp(g, 0.0, 1.0), clamp(b, 0.0, 1.0), clamp(a, 0.0, 1.0))
}

screen Home() {
  let c = eval_order(0.2, 0.5)
  box(width: 80, height: 80, fill: shader(eval_order, else: c)) {
    text("{round(red(c) * 100)},{round(green(c) * 100)},{round(blue(c) * 100)},{round(alpha(c) * 100)}")
  }
}

fn main() { open(Home()) }
"#;
    let phone = Phone::new(source);
    let agsl = &phone.window.screen.shaders[0];
    let shown = phone
        .window
        .parts()
        .into_iter()
        .filter_map(|p| p.text.map(|(_, t)| t))
        .collect::<Vec<_>>()
        .join(" ");
    // Interpreter: neither `return #000000` runs; r = 0.30, g = 0.25, b = 0.25, a = 0.25.
    assert!(
        shown.contains("30,25,25,25"),
        "unexpected interpreter output: {shown}"
    );
    // In AGSL: short-circuit guards wrap RHS `if`-with-`return`, and earlier operands/args are saved in temps.
    assert!(
        agsl.contains("if (_t") && agsl.contains("if (!_t"),
        "expected short-circuit guards in AGSL:\n{agsl}"
    );
    assert!(
        agsl.contains("float _t") && agsl.contains("= _v"),
        "expected LHS/earlier args snapshotted into temporaries before RHS statements:\n{agsl}"
    );
}

#[test]
fn app_functions_shadow_new_language_math_and_color_names() {
    let source = r#"
fn sqrt(x: num) -> num { x + 1.0 }
fn clamp(x: num, lo: num, hi: num) -> num { x + 2.0 }
fn mix(a: num, b: num, t: num) -> num { a + b + t + 3.0 }
fn smoothstep(a: num, b: num, x: num) -> num { x + 4.0 }
fn fract(x: num) -> num { x + 5.0 }
fn atan2(y: num, x: num) -> num { y + x + 6.0 }
fn rgba(r: num, g: num, b: num, a: num) -> num { r + g + b + a + 7.0 }
fn rgb(r: num, g: num, b: num) -> num { r + g + b + 8.0 }
fn red(x: num) -> num { x + 9.0 }
fn green(x: num) -> num { x + 10.0 }
fn blue(x: num) -> num { x + 11.0 }
fn alpha(x: num) -> num { x + 12.0 }
fn with_alpha(x: num, a: num) -> num { x + a + 13.0 }
fn blend(a: num, b: num, t: num) -> num { a + b + t + 14.0 }

fn shaded(u: num) -> Color {
  let v = clamp(u, 0.0, 1.0)
  return if v > 1.5 { #112233 } else { #445566 }
}

screen Home() {
  let sum = sqrt(0.0) + clamp(0.0, 0.0, 1.0) + mix(0.0, 0.0, 0.0) +
    smoothstep(0.0, 1.0, 0.0) + fract(0.0) + atan2(0.0, 0.0) +
    rgba(0.0, 0.0, 0.0, 0.0) + rgb(0.0, 0.0, 0.0) +
    red(0.0) + green(0.0) + blue(0.0) + alpha(0.0) +
    with_alpha(0.0, 0.0) + blend(0.0, 0.0, 0.0)
  box(width: 40, height: 40, fill: shader(shaded, else: #112233)) {
    text("sum={round(sum)}")
  }
}

fn main() { open(Home()) }
"#;
    let phone = Phone::new(source);
    let shown = phone
        .window
        .parts()
        .into_iter()
        .filter_map(|p| p.text.map(|(_, t)| t))
        .collect::<Vec<_>>()
        .join(" ");
    // 1+2+3+...+14 = 105
    assert!(
        shown.contains("sum=105"),
        "app functions must shadow language names, got {shown}"
    );
    // Inside `shaded`, calling app's `clamp` must compile as helper `_f1(...)`, NOT builtin `_clamp(...)`.
    let agsl = &phone.window.screen.shaders[0];
    assert!(
        !agsl.contains("_clamp(") && agsl.contains("_f1("),
        "shader must call app's shadowing clamp helper, got:\n{agsl}"
    );
}
