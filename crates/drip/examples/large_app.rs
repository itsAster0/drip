//! Makes a large Drip app of roughly the asked number of lines, in many files, to measure `drip`.
//!
//! Run: `cargo run --release -p drip --example large_app -- <lines> <folder>`

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const JSON_PLUGIN: &str = include_str!("../../../plugins/json.drip");
const EDIT_PLUGIN: &str = include_str!("../../../plugins/edit.drip");

const HTTP_PLUGIN: &str = "\
pub type Page { body: text, status: int, cookies: private text = \"\" }

pub effect Http(host: text) {
  get(url: text, cookies: private text = \"\") -> Page!
  post(url: text, form: private [text: text] = [:], cookies: private text = \"\") -> Page!
}
";

const HTTP_ANDROID: &str = "use http\nanswer Http\n";
const HTTP_MANIFEST: &str = "\
android {
  permission: \"android.permission.INTERNET\" for Http.get, Http.post
  min: 26
}
";
const HTTP_KT: &str = "class HttpAnswer\n";

/// A plugin with checks of its own, so `drip check` runs them on every call.
const LINT_PLUGIN: &str = "\
pub fn day(pattern: text = \"yyyy-MM-dd\") -> text checked by check_day { pattern }

fn check_day(of: Use) -> [UseWarning] {
  match of.inputs[0].value {
    .Text(\"YYYY\") => [UseWarning {
      code: 1,
      input: \"pattern\",
      message: \"`YYYY` is the year of the week\",
      write: \"\\\"yyyy\\\"\"
    }]
    .LeftOut => [UseWarning {
      code: 2,
      input: \"pattern\",
      message: \"This has no year\",
      write: \"\\\"yyyy-MM-dd\\\"\"
    }]
    _ => []
  }
}

pub fn label(kind: text) -> text checked by check_label { kind }

fn check_label(of: Use) -> [UseWarning] {
  match of.inputs[0].value {
    .Text(\"\") => [UseWarning {
      code: 3,
      input: \"kind\",
      message: \"Empty label\"
    }]
    _ => []
  }
}
";

const MANIFEST: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"drip.large\" android:versionCode=\"1\">
  <uses-sdk android:minSdkVersion=\"26\" />
  <uses-permission android:name=\"android.permission.INTERNET\" />
  <application android:label=\"Large\" />
</manifest>
";

const COMMON: &str = "\
/// Shared types, helpers, theme and looks for the generated app.

pub enum Status {
  Open
  Active(count: int)
  Closed(why: text)
}

pub fn status_text(status: Status) -> text {
  match status {
    .Open => tr(\"Open\")
    .Active(n) => tr(\"{n} active\", one: \"One active\")
    .Closed(why) => why
  }
}

pub fn status_weight(status: Status) -> int {
  match status {
    .Open => 1
    .Active(n) => max(1, n)
    .Closed(_) => 0
  }
}

pub fn clamp_score(score: int) -> int {
  if score < 0 { 0 } else if score > 100 { 100 } else { score }
}

pub fn percent(part: int, whole: int) -> int {
  if whole <= 0 { 0 } else { div(part * 100, whole) }
}

pub theme Base {
  colors { card: #FFFFFF  ink: #16181D  good: #1B7A43  bad: #C0322B  muted: #666B75 }
  space { small: 8  medium: 12  large: 16 }
  fonts { title: font(\"Sans\", 20, bold: true)  small: font(\"Sans\", 13) }
  look card { fill: .card  pad: .medium  gap: .small  corners: 12 }
  look text.title { font: .title  ink: .ink }
  look text.small { font: .small  ink: .muted }
  look text.good { ink: .good }
  look text.bad { ink: .bad }
}
";

/// Roughly how many lines one feature file has.
const LINES_PER_MODULE: usize = 162;
/// How many feature modules one router file groups together.
const GROUP_SIZE: usize = 16;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [lines, folder] = args.as_slice() else {
        eprintln!("Usage: large_app <lines> <folder>");
        std::process::exit(2);
    };
    let target: usize = lines.parse().unwrap_or_else(|_| {
        eprintln!("`{lines}` isn't a number of lines");
        std::process::exit(2);
    });
    let root = PathBuf::from(folder);
    let _ = fs::remove_dir_all(&root);

    let modules = target.saturating_sub(110).div_ceil(LINES_PER_MODULE).max(1);
    let groups = modules.div_ceil(GROUP_SIZE);

    write(&root.join("AndroidManifest.xml"), MANIFEST);
    write(&root.join("plugins/http.drip"), HTTP_PLUGIN);
    write(
        &root.join("plugins/http_android/http_android.drip"),
        HTTP_ANDROID,
    );
    write(
        &root.join("plugins/http_android/plugin.drip"),
        HTTP_MANIFEST,
    );
    write(
        &root.join("plugins/http_android/native/HttpAnswer.kt"),
        HTTP_KT,
    );
    write(&root.join("plugins/json.drip"), JSON_PLUGIN);
    write(&root.join("plugins/edit.drip"), EDIT_PLUGIN);
    write(&root.join("plugins/lint.drip"), LINT_PLUGIN);

    let mut app_lines = 0;
    let mut app_files = 0;
    let mut add_app = |name: &str, text: &str| {
        write(&root.join(name), text);
        app_lines += text.lines().count();
        app_files += 1;
    };

    add_app("common.drip", COMMON);

    let mut hi = String::from(
        "Open\n  = खुला\n\n\
         {n} active\n  one = {n} सक्रिय\n  other = {n} सक्रिय\n\n\
         Dashboard\n  = डैशबोर्ड\n\n\
         Refresh\n  = ताज़ा करें\n\n\
         Only active\n  = केवल सक्रिय\n\n\
         Show all\n  = सभी दिखाएँ\n\n\
         Toggle\n  = बदलें\n\n\
         No items yet\n  = अभी कोई आइटम नहीं\n\n\
         Export\n  = निर्यात\n\n",
    );
    let mut de = String::from(
        "Open\n  = Offen\n\n\
         {n} active\n  one = Eins aktiv\n  other = {n} aktiv\n\n\
         Dashboard\n  = Übersicht\n\n\
         Refresh\n  = Aktualisieren\n\n\
         Only active\n  = Nur aktive\n\n\
         Show all\n  = Alle anzeigen\n\n\
         Toggle\n  = Umschalten\n\n\
         No items yet\n  = Noch keine Einträge\n\n\
         Export\n  = Exportieren\n\n",
    );

    for k in 0..modules {
        let source = feature_module(k);
        add_app(&format!("m{k:03}.drip"), &source);
        let _ = writeln!(hi, "Section {k}\n  = खंड {k}\n");
        let _ = writeln!(
            hi,
            "{{n}} items in section {k}\n  one = खंड {k} में {{n}}\n  other = खंड {k} में {{n}}\n"
        );
        let _ = writeln!(de, "Section {k}\n  = Abschnitt {k}\n");
        let _ = writeln!(
            de,
            "{{n}} items in section {k}\n  one = Ein Eintrag in {k}\n  other = {{n}} Einträge in {k}\n"
        );
    }

    for g in 0..groups {
        let start = g * GROUP_SIZE;
        let end = (start + GROUP_SIZE).min(modules);
        let source = group_module(g, start, end);
        add_app(&format!("g{g:02}.drip"), &source);
    }

    let main_src = main_module(groups, modules);
    add_app("main.drip", &main_src);

    write(&root.join("texts/hi.txt"), &hi);
    write(&root.join("texts/de.txt"), &de);

    println!(
        "Wrote {app_files} app files ({app_lines} lines), 5 plugins, 2 languages to {}",
        root.display()
    );
}

fn feature_module(k: usize) -> String {
    let with_edit = k.is_multiple_of(5);
    // Closures inside views capture their view's scope, and all `() -> nil` closures share one 256-field record.
    let interactive = k < 24;
    let mut s = String::with_capacity(4096);
    let _ = writeln!(s, "// Feature module {k}.");
    let _ = writeln!(s, "use common");
    if with_edit {
        let _ = writeln!(s, "use edit");
    }
    let _ = writeln!(s, "use http");
    let _ = writeln!(s, "use json");
    let _ = writeln!(s, "use lint");
    let _ = writeln!(s, "needs Http(\"api.example.com\")");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub type Item{k} {{");
    let _ = writeln!(s, "  key id: text");
    let _ = writeln!(s, "  title: text");
    let _ = writeln!(s, "  score: int");
    let _ = writeln!(s, "  rate: num");
    let _ = writeln!(s, "  active: bool = true");
    let _ = writeln!(s, "  note: text? = nil");
    let _ = writeln!(s, "  status: common.Status");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub type Summary{k} {{");
    let _ = writeln!(s, "  total: int");
    let _ = writeln!(s, "  active: int");
    let _ = writeln!(s, "  average: int");
    let _ = writeln!(s, "  top: text");
    let _ = writeln!(s, "  updated: text");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "pub saved source items: [Item{k}] = fetch() fresh for 5m"
    );
    let _ = writeln!(s, "pub saved only_active = false");
    let _ = writeln!(s, "state filter_text = \"\"");
    let _ = writeln!(s, "state open_id = \"\"");
    let _ = writeln!(s, "state last_export = \"\"");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn fetch() -> [Item{k}]! {{");
    let _ = writeln!(s, "  let page = Http.get(\"/items/{k}\") else fail");
    let _ = writeln!(
        s,
        "  if page.status != 200 {{ fail(\"Server says {{page.status}}\") }}"
    );
    let _ = writeln!(
        s,
        "  let decoded: [Item{k}] = json.decode(page.body) else fail"
    );
    let _ = writeln!(s, "  return decoded");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "pub fn shown(all: [Item{k}], active_only: bool, query: text) -> [Item{k}] {{"
    );
    let _ = writeln!(
        s,
        "  let base = if active_only {{ all.filter(it => it.active) }} else {{ all }}"
    );
    let _ = writeln!(s, "  if query == \"\" {{ return base }}");
    let _ = writeln!(s, "  return base.filter(it => it.title.has(query))");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn weighted(item: Item{k}) -> int {{");
    let _ = writeln!(s, "  let base = common.clamp_score(item.score)");
    let _ = writeln!(s, "  let mult = common.status_weight(item.status)");
    let _ = writeln!(s, "  return base * mult + {rem}", rem = k % 7);
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn summary(all: [Item{k}]) -> Summary{k} {{");
    let _ = writeln!(s, "  let total = all.len");
    let _ = writeln!(s, "  let active = all.count(it => it.active)");
    let _ = writeln!(s, "  var sum = 0");
    let _ = writeln!(s, "  var best = -1");
    let _ = writeln!(s, "  var top = \"\"");
    let _ = writeln!(s, "  for item in all {{");
    let _ = writeln!(s, "    let w = weighted(item)");
    let _ = writeln!(s, "    sum = sum + w");
    let _ = writeln!(s, "    if w > best {{");
    let _ = writeln!(s, "      best = w");
    let _ = writeln!(s, "      top = item.title");
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "  }}");
    let _ = writeln!(
        s,
        "  let average = if total == 0 {{ 0 }} else {{ div(sum, total) }}"
    );
    let _ = writeln!(s, "  let stamp = lint.day(\"yyyy-MM-dd\")");
    let _ = writeln!(
        s,
        "  return Summary{k} {{ total, active, average, top, updated: stamp }}"
    );
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn payload(all: [Item{k}]) -> text {{");
    let _ = writeln!(s, "  let tag = lint.label(\"m{k:03}\")");
    let _ = writeln!(s, "  let body = json.encode(summary(all))");
    let _ = writeln!(s, "  return \"{{tag}}:{{body}}\"");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn toggle(item: Item{k}) {{");
    let _ = writeln!(s, "  item.active = !item.active");
    let _ = writeln!(
        s,
        "  Http.post(\"/items/{k}/toggle\", form: [\"id\": item.id]) else undo"
    );
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn toggle_id(id: text) {{");
    let _ = writeln!(s, "  for item in items.value {{");
    let _ = writeln!(s, "    if item.id == id {{");
    let _ = writeln!(s, "      toggle(item)");
    let _ = writeln!(s, "      return");
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    if with_edit {
        let _ = writeln!(s, "pub fn draft(item: Item{k}) -> edit.Draft<Item{k}> {{");
        let _ = writeln!(s, "  edit.draft_of(item)");
        let _ = writeln!(s, "}}");
        let _ = writeln!(s);
    }
    let _ = writeln!(s, "pub fn export_now() {{");
    let _ = writeln!(
        s,
        "  let visible = shown(items.value, only_active, filter_text)"
    );
    let _ = writeln!(s, "  last_export = payload(visible)");
    if with_edit {
        let _ = writeln!(s, "  if let first = visible.get(0) {{");
        let _ = writeln!(s, "    let copy = draft(first)");
        let _ = writeln!(s, "    if copy.changed() {{ last_export = \"\" }}");
        let _ = writeln!(s, "  }}");
    }
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn sample_item() -> Item{k} {{");
    let _ = writeln!(s, "  Item{k} {{");
    let _ = writeln!(s, "    id: \"id-{k}\"");
    let _ = writeln!(s, "    title: \"Item {k}\"");
    let _ = writeln!(s, "    score: {score}", score = 40 + (k % 50));
    let _ = writeln!(s, "    rate: {rate}.5", rate = 1 + (k % 9));
    let _ = writeln!(s, "    active: true");
    let _ = writeln!(s, "    note: \"Note {k}\"");
    let _ = writeln!(s, "    status: .Active({cnt})", cnt = 1 + (k % 4));
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub view Row(item: Item{k}) {{");
    let _ = writeln!(s, "  let item_id = item.id");
    let _ = writeln!(s, "  let w = weighted(item)");
    let _ = writeln!(s, "  card {{");
    if interactive {
        let _ = writeln!(
            s,
            "    tap {{ open_id = if open_id == item_id {{ \"\" }} else {{ item_id }} }}"
        );
    }
    let _ = writeln!(s, "    row(justify: .between) {{");
    let _ = writeln!(s, "      text(item.title, .title)");
    let _ = writeln!(
        s,
        "      text(\"{{w}}\", if item.active {{ .good }} else {{ .bad }})"
    );
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "    row(justify: .between) {{");
    let _ = writeln!(s, "      text(common.status_text(item.status), .small)");
    let _ = writeln!(s, "      if let note = item.note {{ text(note, .small) }}");
    let _ = writeln!(s, "    }}");
    if interactive {
        let _ = writeln!(s, "    if open_id == item_id {{");
        let _ = writeln!(s, "      button(tr(\"Toggle\")) {{ toggle_id(item_id) }}");
        let _ = writeln!(s, "    }}");
    } else {
        let _ = writeln!(s, "    if open_id == item_id {{");
        let _ = writeln!(s, "      text(tr(\"Toggle\"), .small)");
        let _ = writeln!(s, "    }}");
    }
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub screen Page() {{");
    let _ = writeln!(
        s,
        "  let visible = shown(items.value, only_active, filter_text)"
    );
    let _ = writeln!(s, "  let n = visible.len");
    let _ = writeln!(s, "  let info = summary(visible)");
    let _ = writeln!(s, "  column(pad: .large, gap: .medium, height: .fill) {{");
    let _ = writeln!(s, "    row(justify: .between) {{");
    let _ = writeln!(s, "      text(tr(\"Section {k}\"), .title)");
    let _ = writeln!(
        s,
        "      text(tr(\"{{n}} items in section {k}\", one: \"One item in section {k}\"), .small)"
    );
    let _ = writeln!(s, "    }}");
    if interactive {
        let _ = writeln!(s, "    row(gap: .small) {{");
        let _ = writeln!(
            s,
            "      button(if only_active {{ tr(\"Show all\") }} else {{ tr(\"Only active\") }}) {{ only_active = !only_active }}"
        );
        let _ = writeln!(s, "      button(tr(\"Refresh\")) {{ items.refresh() }}");
        let _ = writeln!(s, "      button(tr(\"Export\")) {{ export_now() }}");
        let _ = writeln!(s, "    }}");
    } else {
        let _ = writeln!(
            s,
            "    text(if only_active {{ tr(\"Only active\") }} else {{ tr(\"Show all\") }}, .small)"
        );
    }
    let _ = writeln!(
        s,
        "    if last_export != \"\" {{ text(last_export, .small) }}"
    );
    let _ = writeln!(
        s,
        "    text(\"{{info.active}}/{{info.total}} ({{common.percent(info.active, info.total)}}%)\", .small)"
    );
    let _ = writeln!(s, "    page(items, empty: tr(\"No items yet\")) {{ all =>");
    let _ = writeln!(
        s,
        "      list(shown(all, only_active, filter_text), gap: .small) {{ item => Row(item) }}"
    );
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "test \"section {k} summary and screen\" {{");
    let _ = writeln!(s, "  let one = sample_item()");
    let _ = writeln!(s, "  let info = summary([one])");
    let _ = writeln!(
        s,
        "  check(info.total == 1 && info.active == 1 && info.top == \"Item {k}\")"
    );
    let _ = writeln!(s, "  check(payload([one]).has(\"m{k:03}:\"))");
    if with_edit {
        let _ = writeln!(s, "  let d = draft(one)");
        let _ = writeln!(s, "  check(!d.changed())");
    }
    let _ = writeln!(s, "  answer(fetch, [one])");
    let _ = writeln!(s, "  open(Page())");
    let _ = writeln!(s, "  check(shows(\"Item {k}\"))");
    let _ = writeln!(s, "}}");
    s
}

fn group_module(g: usize, start: usize, end: usize) -> String {
    let mut s = String::with_capacity(2048);
    let _ = writeln!(s, "// Router for sections {start}..{end}.");
    let _ = writeln!(s, "use common");
    for k in start..end {
        let _ = writeln!(s, "use m{k:03}");
    }
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn open_section(index: int) {{");
    for (i, k) in (start..end).enumerate() {
        let head = if i == 0 { "if" } else { "else if" };
        let _ = writeln!(s, "  {head} index == {k} {{");
        let _ = writeln!(s, "    m{k:03}.export_now()");
        let _ = writeln!(s, "    go(m{k:03}.Page())");
        let _ = writeln!(s, "  }}");
    }
    let _ = writeln!(s, "  else {{ go(m{start:03}.Page()) }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn digest() -> int {{");
    let _ = writeln!(s, "  var total = 0");
    for k in start..end {
        let _ = writeln!(
            s,
            "  total = total + m{k:03}.payload([m{k:03}.sample_item()]).len"
        );
    }
    let _ = writeln!(s, "  return total");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub view GroupButtons() {{");
    let _ = writeln!(s, "  column(gap: .small) {{");
    for k in start..end {
        let _ = writeln!(
            s,
            "    button(tr(\"Section {k}\")) {{ go(m{k:03}.Page()) }}"
        );
    }
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn group_id() -> int {{ {g} }}");
    s
}

fn main_module(groups: usize, modules: usize) -> String {
    let mut s = String::with_capacity(2048);
    let _ = writeln!(s, "// Entry point for the generated app.");
    let _ = writeln!(s, "use common");
    for g in 0..groups {
        let _ = writeln!(s, "use g{g:02}");
    }
    let _ = writeln!(s);
    let _ = writeln!(s, "state selected_group = 0");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn open_any(index: int) {{");
    let _ = writeln!(s, "  let group = div(index, {GROUP_SIZE})");
    for g in 0..groups {
        let head = if g == 0 { "if" } else { "else if" };
        let _ = writeln!(s, "  {head} group == {g} {{ g{g:02}.open_section(index) }}");
    }
    let _ = writeln!(s, "  else {{ g00.open_section(0) }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "pub fn total_digest() -> int {{");
    let _ = writeln!(s, "  var all = 0");
    for g in 0..groups {
        let _ = writeln!(s, "  all = all + g{g:02}.digest()");
    }
    let _ = writeln!(s, "  return all");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "screen Home() {{");
    let _ = writeln!(s, "  column(pad: .large, gap: .medium, height: .fill) {{");
    let _ = writeln!(s, "    text(tr(\"Dashboard\"), .title)");
    let _ = writeln!(s, "    text(\"{modules} sections\", .small)");
    let _ = writeln!(s, "    scroll {{");
    let _ = writeln!(s, "      column(gap: .small) {{");
    let _ = writeln!(s, "        if selected_group == 0 {{ g00.GroupButtons() }}");
    for g in 1..groups {
        let _ = writeln!(
            s,
            "        else if selected_group == {g} {{ g{g:02}.GroupButtons() }}"
        );
    }
    let _ = writeln!(s, "      }}");
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "    row(gap: .small) {{");
    let _ = writeln!(
        s,
        "      button(tr(\"Refresh\")) {{ open_any(selected_group * {GROUP_SIZE}) }}"
    );
    let _ = writeln!(s, "    }}");
    let _ = writeln!(s, "  }}");
    let _ = writeln!(s, "}}");
    let _ = writeln!(s);
    let _ = writeln!(s, "fn main() {{ open(Home()) }}");
    let _ = writeln!(s);
    let _ = writeln!(s, "test \"dashboard opens and digests\" {{");
    let _ = writeln!(s, "  check(total_digest() > 0)");
    let _ = writeln!(s, "  open(Home())");
    let _ = writeln!(s, "  check(shows(\"Dashboard\"))");
    let _ = writeln!(s, "}}");
    s
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}
