//! Slow-run warnings while developing. Never compiled into a release build for a store.

use crate::engine::Phone;
use crate::values::Say;
use drip_engine::live::{Live, Views};
use drip_vm::slow::{Sample, cpu_ns};
use drip_vm::{Place, Vm};
use std::collections::{BTreeSet, HashMap};

/// One 60 Hz phone frame is 16.7 ms; holding the engine thread for 16 ms guarantees a dropped frame.
pub const LIMIT_NS: u64 = 16_000_000;

/// Adding this much lasting heap in one run suggests loading less at once.
const LARGE_ALLOC_BYTES: usize = 4 << 20;

/// Header written by `drip_compiler::Lines::encode`.
const LINES_HEADER: &[u8] = b"DRIPLINE\x02";

struct FileLines {
    path: String,
    text: String,
    starts: Vec<usize>,
}

impl FileLines {
    fn new(path: String, text: String) -> Self {
        let mut starts = vec![0];
        for (at, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(at + 1);
            }
        }
        Self { path, text, starts }
    }

    /// 1-based line number for a byte offset.
    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset).max(1)
    }

    fn line_text(&self, line: usize) -> &str {
        self.text.lines().nth(line.saturating_sub(1)).unwrap_or("")
    }
}

#[derive(Clone, Copy)]
struct Site {
    file: usize,
    start: usize,
    site: u32,
}

struct FuncLines {
    sites: Vec<Site>,
    /// `(file, span.start, site)` per instruction.
    places: Vec<(usize, usize, u32)>,
}

/// Decoded `.lines` table (`DRIPLINE\x02`), without depending on `drip-compiler`.
pub struct LineMap {
    files: Vec<FileLines>,
    funcs: Vec<FuncLines>,
}

impl LineMap {
    /// Returns `None` on malformed or truncated bytes; never panics.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes.strip_prefix(LINES_HEADER)?);
        let raw_files = from.list(|r| Some((r.text()?, r.text()?)))?;
        // Strip the app folder prefix of the entry file so paths show as `main.drip` or `plugins/json.drip`.
        let base = raw_files
            .first()
            .and_then(|(path, _)| path.rsplit_once('/').map(|(dir, _)| format!("{dir}/")))
            .unwrap_or_default();
        let files: Vec<FileLines> = raw_files
            .into_iter()
            .map(|(path, text)| {
                let short = if !base.is_empty() {
                    path.strip_prefix(&base).unwrap_or(&path).to_owned()
                } else {
                    path
                };
                FileLines::new(short, text)
            })
            .collect();
        // Skip `names` and `stops`.
        let _ = from.list(Reader::text)?;
        let _ = from.list(Reader::text)?;
        let funcs = from.list(|r| {
            let _owner = r.number()?;
            let sites = r.list(|r| {
                let _owner = r.number()?;
                let (file, start, site) = r.spot()?;
                Some(Site { file, start, site })
            })?;
            let places = r.list(Reader::spot)?;
            Some(FuncLines { sites, places })
        })?;
        // Text slice sites only matter when explaining a range error.
        for _ in 0..from.number()? {
            from.number()?;
            from.number()?;
        }
        from.0.is_empty().then_some(Self { files, funcs })
    }

    /// Resolves `(place, callers)` to the first file and 1-based line in app, library or plugin code,
    /// stepping through inlined sites and out of built-in `language.drip` frames.
    pub fn resolve(&self, place: Place, callers: &[Place]) -> Option<(&str, usize)> {
        for &target in std::iter::once(&place).chain(callers) {
            let Some(func) = self.funcs.get(target.func) else {
                continue;
            };
            let mut cur = func.places.get(target.at).copied();
            for _ in 0..=func.sites.len() {
                let Some((file, start, site)) = cur else {
                    break;
                };
                if let Some(info) = self.files.get(file) {
                    return Some((&info.path, info.line_of(start)));
                }
                cur = (site as usize)
                    .checked_sub(1)
                    .and_then(|idx| func.sites.get(idx))
                    .map(|s| (s.file, s.start, s.site));
            }
        }
        None
    }

    /// If `func` belongs to an `on change(expr)` declaration, extracts `expr` from its source line.
    fn on_change_expr(&self, func: usize) -> Option<String> {
        let info = self.funcs.get(func)?;
        let &(file, start, _) = info
            .places
            .iter()
            .find(|&&(f, _, _)| f < self.files.len())?;
        let file = self.files.get(file)?;
        let line = file.line_of(start);
        for candidate in (line.saturating_sub(3).max(1)..=line).rev() {
            let text = file.line_text(candidate);
            if let Some(rest) = text.split_once("on change(").map(|(_, r)| r)
                && let Some((expr, _)) = rest.split_once(')')
            {
                let expr = expr.split(',').next().unwrap_or(expr).trim();
                if !expr.is_empty() && expr.len() <= 32 {
                    return Some(expr.to_owned());
                }
            }
        }
        None
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self) -> Option<usize> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        usize::try_from(u32::from_le_bytes(*bytes)).ok()
    }

    fn text(&mut self) -> Option<String> {
        let len = self.number()?;
        let (bytes, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.number()?;
        let mut out = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            out.push(item(self)?);
        }
        Some(out)
    }

    fn spot(&mut self) -> Option<(usize, usize, u32)> {
        let file = self.number()?;
        let start = self.number()?;
        let _end = self.number()?;
        let site = u32::try_from(self.number()?).ok()?;
        Some((file, start, site))
    }
}

struct ActiveRun {
    event: String,
    is_worker: bool,
    start_cpu: u64,
    event_cpu: u64,
    present_cpu: u64,
    used_before: usize,
    screen_before: Option<(u64, String)>,
}

/// Watches engine-thread runs in development builds and emits one warning per slow place.
pub struct SlowWatch {
    enabled: bool,
    limit_ns: u64,
    lines: Vec<(u64, LineMap)>,
    pending_lines: Option<LineMap>,
    warned: BTreeSet<String>,
    pending_calls: HashMap<u64, String>,
    active: Option<ActiveRun>,
}

impl SlowWatch {
    pub fn new(enabled: bool, lines: Option<&[u8]>) -> Self {
        let mut watch = Self {
            enabled,
            limit_ns: LIMIT_NS,
            lines: Vec::new(),
            pending_lines: None,
            warned: BTreeSet::new(),
            pending_calls: HashMap::new(),
            active: None,
        };
        if let Some(bytes) = lines
            && let Some(map) = LineMap::decode(bytes)
        {
            watch.lines.push((0, map));
        }
        watch
    }

    #[cfg(test)]
    pub fn set_limit_ms(&mut self, ms: u64) {
        self.limit_ns = ms.saturating_mul(1_000_000);
    }

    #[cfg(test)]
    pub fn enable_with_lines(&mut self, bytes: &[u8]) {
        self.enabled = true;
        self.lines.clear();
        self.set_lines(bytes);
    }

    /// Loads a `.lines` blob. If no edit has happened yet and version 0 has none, attaches to 0;
    /// otherwise keeps it ready for the next `News::Edit`.
    pub fn set_lines(&mut self, bytes: &[u8]) {
        let Some(map) = LineMap::decode(bytes) else {
            return;
        };
        if self.lines.is_empty() {
            self.lines.push((0, map));
        } else {
            self.pending_lines = Some(map);
        }
    }

    /// Called after `App::edit` loads a new version: clears deduplicated places and attaches new lines.
    pub fn on_edit(&mut self, newest: u64, versions: &[u64]) {
        self.warned.clear();
        self.lines.retain(|(v, _)| versions.contains(v));
        if let Some(map) = self.pending_lines.take() {
            self.lines.retain(|(v, _)| *v != newest);
            self.lines.push((newest, map));
        }
    }

    pub fn note_call(&mut self, call: u64, name: String) {
        if self.enabled {
            self.pending_calls.insert(call, name);
        }
    }

    pub fn cancel_call(&mut self, call: u64) {
        self.pending_calls.remove(&call);
    }

    pub fn take_call(&mut self, call: u64) -> Option<String> {
        self.pending_calls.remove(&call)
    }

    /// Starts measuring `App::new` (first values + `main`).
    pub fn begin_startup(&mut self, vm: &mut Vm) {
        if !self.enabled {
            return;
        }
        vm.begin_slow();
        let now = cpu_ns();
        self.active = Some(ActiveRun {
            event: "starting the app".into(),
            is_worker: false,
            start_cpu: now,
            event_cpu: 0,
            present_cpu: 0,
            used_before: vm.used(),
            screen_before: None,
        });
    }

    /// Finishes measuring `App::new` (before the first window arrives).
    pub fn finish_startup(&mut self, live: &mut Live<Vm>, phone: &mut dyn Phone) {
        if !self.enabled || self.active.is_none() {
            return;
        }
        self.finish(live, phone);
    }

    /// Begins one event segment (`deliver`, `at`, `hear`, `worked`).
    pub fn begin_segment(&mut self, live: &mut Live<Vm>) -> (u64, u64) {
        if !self.enabled {
            return (0, 0);
        }
        live.last_on = None;
        if self.active.is_none() {
            let screen_before = live.views.top_screen(&live.vm);
            let used_before = live.vm.used();
            live.vm.begin_slow();
            let now = cpu_ns();
            self.active = Some(ActiveRun {
                event: String::new(),
                is_worker: false,
                start_cpu: now,
                event_cpu: 0,
                present_cpu: 0,
                used_before,
                screen_before,
            });
            return (now, 0);
        }
        (cpu_ns(), live.vm.slow_gc_ns())
    }

    /// Ends one event segment and attributes the dominant event name in this frame.
    pub fn end_segment(
        &mut self,
        vm: &Vm,
        event: String,
        is_worker: bool,
        start_cpu: u64,
        start_gc: u64,
    ) {
        if !self.enabled {
            return;
        }
        let Some(active) = &mut self.active else {
            return;
        };
        let dt = cpu_ns()
            .saturating_sub(start_cpu)
            .saturating_sub(vm.slow_gc_ns().saturating_sub(start_gc));
        if active.event.is_empty() || dt > active.event_cpu {
            active.event = event;
            active.is_worker = is_worker;
            active.event_cpu = dt;
        }
    }

    /// Begins measuring `present` (drawing views + layout + text measurement).
    pub fn begin_present(&mut self, live: &mut Live<Vm>) -> (u64, u64) {
        if !self.enabled {
            return (0, 0);
        }
        if self.active.is_none() {
            let screen_before = live.views.top_screen(&live.vm);
            let used_before = live.vm.used();
            live.vm.begin_slow();
            let now = cpu_ns();
            self.active = Some(ActiveRun {
                event: "drawing the screen".into(),
                is_worker: false,
                start_cpu: now,
                event_cpu: 0,
                present_cpu: 0,
                used_before,
                screen_before,
            });
            return (now, 0);
        }
        (cpu_ns(), live.vm.slow_gc_ns())
    }

    /// Finishes `present` and warns if the whole engine-thread run (minus GC) crossed the limit.
    pub fn finish_present(
        &mut self,
        live: &mut Live<Vm>,
        phone: &mut dyn Phone,
        p_cpu: u64,
        p_gc: u64,
    ) {
        if !self.enabled {
            return;
        }
        let Some(active) = &mut self.active else {
            return;
        };
        let present_dt = cpu_ns()
            .saturating_sub(p_cpu)
            .saturating_sub(live.vm.slow_gc_ns().saturating_sub(p_gc));
        active.present_cpu = active.present_cpu.saturating_add(present_dt);
        self.finish(live, phone);
    }

    /// Discards an active measurement when the engine runs without a screen (background job).
    pub fn cancel(&mut self, vm: &mut Vm) {
        if self.active.take().is_some() {
            let _ = vm.take_slow();
        }
    }

    fn finish(&mut self, live: &mut Live<Vm>, phone: &mut dyn Phone) {
        let Some(active) = self.active.take() else {
            return;
        };
        let run = live.vm.take_slow();
        let total_ns = cpu_ns()
            .saturating_sub(active.start_cpu)
            .saturating_sub(run.gc_ns);
        if total_ns < self.limit_ns {
            return;
        }
        let drawing_dominated = active.present_cpu.saturating_mul(2) >= total_ns;
        let resolved = self.resolve_hot(&run.samples);
        let hot = resolved
            .as_ref()
            .map(|(sample, _)| *sample)
            .or(run.samples.first());

        // Refine the event name when a new screen opened or an `on` / `on change` handler did the work.
        let mut event = if active.event.is_empty() {
            "this event".into()
        } else {
            active.event
        };
        let screen_after = live.views.top_screen(&live.vm);
        let opened_new = screen_after.as_ref().map(|it| it.0)
            != active.screen_before.as_ref().map(|it| it.0)
            && screen_after.is_some();
        if opened_new && drawing_dominated {
            let name = screen_after.as_ref().map_or("", |it| it.1.as_str());
            event = if name.is_empty() {
                "opening a screen".into()
            } else {
                format!("opening {name}")
            };
        } else if let Some(refined) = self.refine_from_sample(live, hot, drawing_dominated) {
            event = refined;
        }

        // Choose the most fitting way out.
        let alloc_delta = live.vm.used().saturating_sub(active.used_before);
        let way_out = if drawing_dominated && live.views.has_large_column() {
            "use `list` in place of a loop in a `column`"
        } else if active.is_worker
            || alloc_delta >= LARGE_ALLOC_BYTES
            || (drawing_dominated && run.vm_ns.saturating_mul(2) < total_ns)
        {
            "load less at once"
        } else if hot.is_some_and(|s| live.vm.loop_sets_state(s.version, s.place)) {
            "add `wait(1ms)` now and then"
        } else {
            "use a worker fn"
        };

        let place_text = match &resolved {
            Some((_, Some(loc))) => Some(loc.clone()),
            _ => hot.map(|s| format!("{}:{}", s.place.func, s.place.at)),
        };
        let dedup = place_text
            .clone()
            .unwrap_or_else(|| format!("layout:{event}"));
        if !self.warned.insert(dedup) {
            return;
        }
        let ms = (total_ns.saturating_add(500_000)) / 1_000_000;
        let message = match place_text {
            Some(at) => format!("{event} held up the screen for {ms} ms, at {at}: {way_out}"),
            None => format!("{event} held up the screen for {ms} ms: {way_out}"),
        };
        phone.say(&Say::Trouble(&message));
    }

    fn map_for(&self, version: u64) -> Option<&LineMap> {
        self.lines
            .iter()
            .find(|(v, _)| *v == version)
            .map(|(_, map)| map)
    }

    fn resolve_hot<'a>(&self, samples: &'a [Sample]) -> Option<(&'a Sample, Option<String>)> {
        for sample in samples {
            if let Some(map) = self.map_for(sample.version)
                && let Some((file, line)) = map.resolve(sample.place, &sample.callers)
            {
                return Some((sample, Some(format!("{file}:{line}"))));
            }
        }
        samples.first().map(|s| (s, None))
    }

    fn refine_from_sample(
        &self,
        live: &Live<Vm>,
        hot: Option<&Sample>,
        drawing_dominated: bool,
    ) -> Option<String> {
        if let Some(sample) = hot {
            let entry = sample.callers.last().copied().unwrap_or(sample.place).func;
            if let Some(source) = live.vm.source_changed_by(sample.version, entry) {
                let short = source.rsplit_once('.').map_or(source, |(_, s)| s);
                return Some(format!("on {short}.changed"));
            }
            if let Some((name, after, every)) = live.vm.start_of_func(sample.version, entry) {
                if after && name.ends_with(" change") {
                    if let Some(expr) = self
                        .map_for(sample.version)
                        .and_then(|map| map.on_change_expr(entry))
                    {
                        return Some(format!("on change of {expr}"));
                    }
                    return Some("on change".into());
                }
                if every {
                    return Some("a timer".into());
                }
            }
        }
        if drawing_dominated && let Some((kind, target)) = &live.last_on {
            return Some(match *kind {
                "change" => {
                    if let Some(sample) = hot
                        && let Some(expr) = self.map_for(sample.version).and_then(|map| {
                            let entry = sample.callers.last().copied().unwrap_or(sample.place).func;
                            map.on_change_expr(entry)
                        })
                    {
                        format!("on change of {expr}")
                    } else if target.is_empty() {
                        "on change".into()
                    } else {
                        format!("on change in {target}")
                    }
                }
                "every" => "a timer".into(),
                "open" => format!("opening {target}"),
                "sent" => format!("on {target}"),
                "drag" => "dragging".into(),
                "past" => "scrolling past a place".into(),
                "turned" => "scrolling the other way".into(),
                "back" => "going back".into(),
                _ => return None,
            });
        }
        None
    }

    /// Names a renderer event before `live.deliver` mutates the tree.
    pub fn describe_event(views: &Views, vm: &Vm, has_window: bool, bytes: &[u8]) -> String {
        let Some(&kind) = bytes.first() else {
            return "this event".into();
        };
        let node = bytes
            .get(1..5)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes);
        let label = node.and_then(|n| views.node_label(n));
        match kind {
            1 => match label {
                Some(name) => format!("the tap on \"{name}\""),
                None => "this tap".into(),
            },
            2 => match label {
                Some(name) => format!("the long press on \"{name}\""),
                None => "this long press".into(),
            },
            3 | 11 | 15 => "dragging".into(),
            4 | 18 => "scrolling".into(),
            5 => match label {
                Some(name) => format!("on change of \"{name}\""),
                None => "on change of a field".into(),
            },
            6 => match label {
                Some(name) => format!("submitting \"{name}\""),
                None => "submitting a field".into(),
            },
            7 => match label {
                Some(name) => format!("leaving \"{name}\""),
                None => "focusing a field".into(),
            },
            8 => "going back".into(),
            9 => {
                if !has_window {
                    match views.top_screen(vm) {
                        Some((_, name)) if !name.is_empty() => format!("opening {name}"),
                        _ => "opening the screen".into(),
                    }
                } else {
                    "resizing the screen".into()
                }
            }
            12 => match label {
                Some(name) => format!("the tap on \"{name}\""),
                None => "this link".into(),
            },
            13 => "this action".into(),
            17 => "a native view event".into(),
            _ => "this event".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::tests::{Runs, Test};
    use crate::values::News;
    use drip_compiler::typed::DeclKind;
    use drip_compiler::{Source, build_for, check};
    use drip_engine::window::Window;

    /// Compiles multi-file sources into `(module_bytes, lines_bytes)` as `drip build` does.
    fn build_with_lines(files: &[(&str, &str, bool)]) -> (Vec<u8>, Vec<u8>) {
        let sources: Vec<Source> = files
            .iter()
            .map(|&(name, text, plugin)| Source { name, text, plugin })
            .collect();
        let checked = check(&sources);
        let typed = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let main = typed
            .decls
            .iter()
            .position(|it| it.name == "main" && matches!(it.kind, DeclKind::Fn(_)))
            .expect("main");
        let built = build_for(&typed, &[main], &|_, _| true).unwrap();
        let shown: Vec<(String, &str)> = files
            .iter()
            .map(|&(name, text, plugin)| {
                let path = if plugin {
                    format!("plugins/{name}.drip")
                } else {
                    format!("{name}.drip")
                };
                (path, text)
            })
            .collect();
        let shown_ref: Vec<(&str, &str)> = shown.iter().map(|(p, t)| (p.as_str(), *t)).collect();
        let lines = built.lines(&shown_ref).encode();
        (drip_code::encode(&built.module), lines)
    }

    fn start_with_lines(files: &[(&str, &str, bool)], limit_ms: u64) -> Runs {
        let (module, lines) = build_with_lines(files);
        let mut runs = Runs::of(&module);
        runs.app.set_slow_lines(&lines);
        runs.app.set_slow_limit_ms(limit_ms);
        runs
    }

    #[test]
    fn line_map_rejects_damaged_bytes_without_panicking() {
        assert!(LineMap::decode(b"").is_none());
        assert!(LineMap::decode(b"DRIPLINE\x02").is_none());
        assert!(LineMap::decode(b"DRIPLINE\x02\x00\x00\x00\x00").is_none());
        let (_, lines) = build_with_lines(&[(
            "main",
            "screen Home() { text(\"hi\") }\nfn main() { open(Home()) }\n",
            false,
        )]);
        for cut in 0..lines.len().min(64) {
            assert!(LineMap::decode(&lines[..cut]).is_none(), "cut at {cut}");
        }
        assert!(LineMap::decode(&lines).is_some());
    }

    #[test]
    fn slow_tap_warns_once_with_file_and_line_and_fast_tap_stays_quiet() {
        let main = r#"state out = 0
fn work(n: int) -> int {
  var s = 0
  for i in 0..n { s += (i * 3) % 17 }
  return s
}
screen Home() {
  text("{out}")
  button("Fast") { out = work(500) }
  button("Slow") { out = work(8000000) }
}
fn main() { open(Home()) }
"#;
        let mut runs = start_with_lines(&[("main", main, false)], 16);
        runs.press("Fast");
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);

        runs.press("Slow");
        assert_eq!(runs.phone.troubles.len(), 1, "{:?}", runs.phone.troubles);
        let msg = &runs.phone.troubles[0];
        assert!(
            msg.starts_with("the tap on \"Slow\" held up the screen for "),
            "{msg}"
        );
        assert!(msg.contains("at main.drip:4:"), "{msg}");
        assert!(msg.ends_with("use a worker fn"), "{msg}");

        // Second tap on the same button does not warn again.
        runs.press("Slow");
        assert_eq!(runs.phone.troubles.len(), 1, "{:?}", runs.phone.troubles);

        // After an edit, the deduplication resets.
        let (module, lines) = build_with_lines(&[("main", main, false)]);
        runs.hear(News::Lines(lines));
        runs.hear(News::Edit(module));
        runs.press("Slow");
        assert_eq!(runs.phone.troubles.len(), 2, "{:?}", runs.phone.troubles);
    }

    #[test]
    fn resolves_lines_in_library_file_and_plugin() {
        let lib = r#"pub fn crunch(n: int) -> int {
  var s = 0
  for i in 0..n { s += (i * 5) % 19 }
  return s
}
"#;
        let plug = r#"pub fn heavy(n: int) -> int {
  var s = 0
  for i in 0..n { s += (i * 7) % 23 }
  return s
}
"#;
        let main = r#"use helpers
use calc
state out = 0
screen Home() {
  text("{out}")
  button("Lib") { out = helpers.crunch(8000000) }
  button("Plug") { out = calc.heavy(8000000) }
}
fn main() { open(Home()) }
"#;
        let mut runs = start_with_lines(
            &[
                ("main", main, false),
                ("helpers", lib, false),
                ("calc", plug, true),
            ],
            16,
        );
        runs.press("Lib");
        assert_eq!(runs.phone.troubles.len(), 1, "{:?}", runs.phone.troubles);
        assert!(
            runs.phone.troubles[0].contains("at helpers.drip:3:"),
            "{:?}",
            runs.phone.troubles
        );
        runs.press("Plug");
        assert_eq!(runs.phone.troubles.len(), 2, "{:?}", runs.phone.troubles);
        assert!(
            runs.phone.troubles[1].contains("at plugins/calc.drip:3:"),
            "{:?}",
            runs.phone.troubles
        );
    }

    #[test]
    fn state_loop_suggests_wait_and_large_column_suggests_list() {
        let main = r#"state total = 0
state show_big = false
screen Home() {
  text("{total}")
  button("Bump") {
    for i in 0..3000000 { total += 1 }
  }
  button("Open") { show_big = true }
  if show_big {
    column {
      for i in 0..2500 { text("row {i}") }
    }
  }
}
fn main() { open(Home()) }
"#;
        let mut runs = start_with_lines(&[("main", main, false)], 5);
        runs.press("Bump");
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|m| m.contains("add `wait(1ms)` now and then")),
            "{:?}",
            runs.phone.troubles
        );
        runs.phone.troubles.clear();
        runs.press("Open");
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|m| m.contains("use `list` in place of a loop in a `column`")),
            "{:?}",
            runs.phone.troubles
        );
    }

    #[test]
    fn names_on_change_and_timer_and_never_leaks_private_label() {
        let main = r#"state query = ""
state ticks = 0
state secret: private text = "TOP_SECRET"
on change(query) {
  var s = 0
  for i in 0..8000000 { s += i % 13 }
  log("{s}")
}
on every(50ms) {
  var s = 0
  for i in 0..8000000 { s += i % 11 }
  ticks = s
}
screen Home() {
  text("{ticks}")
  input(value: query, hint: "Search") { new => query = new }
  card {
    tap {
      var s = 0
      for i in 0..8000000 { s += i % 7 }
      ticks = s
    }
    text(secret)
  }
}
fn main() { open(Home()) }
"#;
        let mut runs = start_with_lines(&[("main", main, false)], 16);
        runs.write("a", "Search");
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|m| m.contains("on change of query") && m.contains("at main.drip:6:")),
            "{:?}",
            runs.phone.troubles
        );
        runs.phone.troubles.clear();
        runs.wait(60);
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|m| m.starts_with("a timer held up the screen")
                    && m.contains("at main.drip:11:")),
            "{:?}",
            runs.phone.troubles
        );
        runs.phone.troubles.clear();
        runs.press("TOP_SECRET");
        assert_eq!(runs.phone.troubles.len(), 1, "{:?}", runs.phone.troubles);
        let msg = &runs.phone.troubles[0];
        assert!(!msg.contains("TOP_SECRET"), "private text leaked: {msg}");
        assert!(msg.starts_with("this tap held up the screen"), "{msg}");
    }

    #[test]
    fn worker_fn_does_not_warn_on_engine_thread() {
        let main = r#"state result = 0
worker fn heavy(n: int) -> int {
  var s = 0
  for i in 0..n { s += (i * 3) % 17 }
  return s
}
screen Home() {
  text("{result}")
  button("Work") { result = heavy(3500000) }
}
fn main() { open(Home()) }
"#;
        let (module, lines) = build_with_lines(&[("main", main, false)]);
        let mut phone = Test::default();
        let now = crate::app::Now {
            clock: 1_780_000_000_000,
            run: std::time::Duration::from_secs(1),
        };
        let loaded = crate::app::load(&module).unwrap();
        let mut app = App::with_lines(
            loaded,
            None,
            now,
            None,
            String::new(),
            crate::replay::Replays::default(),
            Some(&lines),
            &mut phone,
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let config = drip_vm::workers::Config::for_app(crate::app::LIMITS, app.settings());
        app.work_beside(drip_vm::workers::Workers::new(
            config,
            std::sync::Arc::new(move |done| {
                let _ = tx.send(done);
            }),
        ));
        app.deliver(&Window::begins(), &mut phone).unwrap();
        app.present(&mut phone).unwrap();
        let parent = |node| app.views().parent(node);
        let tap = phone.window.press("Work", "", parent).unwrap();
        app.deliver(&tap, &mut phone).unwrap();
        app.present(&mut phone).unwrap();
        let done = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        app.worked(done, &mut phone);
        app.present(&mut phone).unwrap();
        assert!(phone.troubles.is_empty(), "{:?}", phone.troubles);
        assert!(phone.window.shows("27999992") || !phone.window.shows("0"));
    }

    #[test]
    fn opening_screen_names_the_screen_and_suggests_list_for_column_loop() {
        let main = r#"screen Detail() {
  column {
    for i in 0..2500 { text("item {i}") }
  }
}
screen Home() {
  button("More") { go(Detail()) }
}
fn main() { open(Home()) }
"#;
        let mut runs = start_with_lines(&[("main", main, false)], 2);
        runs.press("More");
        assert!(
            runs.phone.troubles.iter().any(|m| {
                m.starts_with("opening Detail held up the screen")
                    && m.contains("use `list` in place of a loop in a `column`")
            }),
            "{:?}",
            runs.phone.troubles
        );
    }
}
