//! Warns (`W11`) when a built-in part gets a look field that the engine ignores for that part.

use super::Checker;
use crate::error::Span;
use crate::typed::*;
use std::collections::HashSet;

// Field groups matching the fields of `Look` in `language.drip`.
const PAD: u32 = 1 << 0;
const SIZE: u32 = 1 << 1;
const GAP: u32 = 1 << 2;
const ALIGN: u32 = 1 << 3;
const JUSTIFY: u32 = 1 << 4;
const FILL: u32 = 1 << 5;
const GRADIENT: u32 = 1 << 6;
const OPACITY: u32 = 1 << 7;
const BLUR: u32 = 1 << 8;
const CORNERS: u32 = 1 << 9;
const BOX_EDGE: u32 = 1 << 10;
const INK: u32 = 1 << 11;
const FONT: u32 = 1 << 12;
const TEXT_ALIGN: u32 = 1 << 13;
const LINES: u32 = 1 << 14;
const WAYS: u32 = 1 << 15;
const TRANSITION: u32 = 1 << 16;
const SCALE: u32 = 1 << 17;
const TRANSFORM: u32 = 1 << 18;
const LETTER_INPUT: u32 = 1 << 19;
const LETTER_DECOR: u32 = 1 << 20;
const LETTERS: u32 = LETTER_INPUT | LETTER_DECOR;
const SHRINK_TO: u32 = 1 << 21;
const EFFECTS: u32 = 1 << 22;

/// Visual fields that only a box (`!plain`) draws; wrapping in a `row`/`box` makes them work.
const BOX_VISUAL: u32 =
    FILL | GRADIENT | OPACITY | BLUR | CORNERS | BOX_EDGE | SCALE | TRANSFORM | EFFECTS;
const BOX_BASE: u32 = PAD | SIZE | BOX_VISUAL | INK | FONT | LETTERS | WAYS | TRANSITION;
const CONTAINER: u32 = BOX_BASE | GAP | ALIGN | JUSTIFY;
/// Fields that `pressed { .. }` changes on a box: those of `Pressed` in `layout/wire.rs`.
const PRESSED_FIELDS: u32 = OPACITY | SCALE | FILL | CORNERS | TRANSFORM;

fn field_group(name: &str) -> u32 {
    match name {
        "pad" | "pad_x" | "pad_y" | "pad_start" | "pad_end" | "pad_top" | "pad_bottom" => PAD,
        "width" | "height" | "least_width" | "least_height" | "most_width" | "most_height" => SIZE,
        "gap" => GAP,
        "align" => ALIGN,
        "justify" => JUSTIFY,
        "fill" => FILL,
        "gradient" | "gradient_angle" => GRADIENT,
        "opacity" => OPACITY,
        "blur" => BLUR,
        "corners"
        | "corners_top"
        | "corners_bottom"
        | "corners_start"
        | "corners_end"
        | "corners_top_start"
        | "corners_top_end"
        | "corners_bottom_start"
        | "corners_bottom_end" => CORNERS,
        "border" | "border_dash" | "shadow" | "clip" => BOX_EDGE,
        "ink" => INK,
        "font" => FONT,
        "slanted" | "even_digits" => LETTER_INPUT,
        "underline" | "strike" => LETTER_DECOR,
        "text_align" => TEXT_ALIGN,
        "lines" => LINES,
        "shrink_to" => SHRINK_TO,
        "enter" | "exit" => WAYS,
        "transition" => TRANSITION,
        "scale" => SCALE,
        "move_x" | "move_y" | "rotate" | "cut_top" | "cut_bottom" => TRANSFORM,
        "effects" => EFFECTS,
        _ => 0,
    }
}

/// What one built-in engine-drawn part really uses from a `Look` (verified against `drip-engine`).
#[derive(Clone, Copy)]
struct PartRule {
    /// Bitmask of field groups that have an effect on this part (including inherited `ink`/`font`).
    uses: u32,
    /// Whether `enter`/`exit` `.Fade` runs (`layout/ways.rs`).
    fade: bool,
    /// Whether `enter`/`exit` `.Grow` runs (`layout/ways.rs`).
    grow: bool,
    /// Whether `pressed { .. }` animates on this part (`live/views/tree.rs`).
    pressed: bool,
}

/// Single table of what each built-in engine part uses from `Look`.
fn part_rule(name: &str, holds_children: bool) -> Option<PartRule> {
    let box_all = PartRule {
        uses: CONTAINER,
        fade: true,
        grow: true,
        pressed: true,
    };
    Some(match name {
        // Boxes and containers (`!plain`, `part == 1`).
        "box" | "card" | "column" | "row" | "grid" | "zooms" | "behind_bars" | "sized" => box_all,
        "stack" => PartRule {
            uses: CONTAINER & !GAP,
            ..box_all
        },
        "arranged" | "labels" => PartRule {
            uses: CONTAINER & !(ALIGN | JUSTIFY),
            ..box_all
        },
        "button" => PartRule {
            uses: (CONTAINER & !GAP) | TEXT_ALIGN | LINES | SHRINK_TO,
            ..box_all
        },
        "input" => PartRule {
            uses: (CONTAINER & !GAP & !LETTER_DECOR) | LINES,
            ..box_all
        },
        // `above` and `themed` reset `Worn` inheritance; `ink` still colours `border`.
        "above" | "themed" => PartRule {
            uses: CONTAINER & !(FONT | LETTERS),
            ..box_all
        },
        // `phone` with a body is `PhoneHolder` (`!plain`, `part == 8`: Slide only).
        "phone" if holds_children => PartRule {
            uses: CONTAINER,
            fade: false,
            grow: false,
            pressed: true,
        },
        // `phone` without a body is a leaf (`plain`, `part == 7`: Slide only).
        "phone" => PartRule {
            uses: PAD | SIZE | WAYS | TRANSITION,
            fade: false,
            grow: false,
            pressed: false,
        },
        // Scrolling containers (`plain`, `part == 6`: inherit `ink`/`font`/letters, Slide only).
        "scroll" | "list" | "pages" => PartRule {
            uses: PAD | SIZE | GAP | ALIGN | JUSTIFY | INK | FONT | LETTERS | WAYS | TRANSITION,
            fade: false,
            grow: false,
            pressed: false,
        },
        // `space` (`plain`, `Kind::Space`, not shown).
        "space" => PartRule {
            uses: PAD | SIZE,
            fade: false,
            grow: false,
            pressed: false,
        },
        // Text leaves (`plain`, `can_fade`, `fill` = text highlight).
        "text" | "counting" | "link" => PartRule {
            uses: PAD
                | SIZE
                | FILL
                | OPACITY
                | INK
                | FONT
                | LETTERS
                | TEXT_ALIGN
                | LINES
                | SHRINK_TO
                | WAYS
                | TRANSITION,
            fade: true,
            grow: false,
            pressed: false,
        },
        // `paragraph` (`plain`, `can_fade`; pieces use their own `fill`, paragraph itself does not).
        "paragraph" => PartRule {
            uses: PAD
                | SIZE
                | OPACITY
                | INK
                | FONT
                | LETTERS
                | TEXT_ALIGN
                | LINES
                | SHRINK_TO
                | WAYS
                | TRANSITION,
            fade: true,
            grow: false,
            pressed: false,
        },
        // `canvas` (`plain`, `can_fade`).
        "canvas" => PartRule {
            uses: PAD | SIZE | OPACITY | WAYS | TRANSITION,
            fade: true,
            grow: false,
            pressed: false,
        },
        // `image` (`plain`, reads `corners*` into `Content::Image`, Slide only).
        "image" => PartRule {
            uses: PAD | SIZE | CORNERS | WAYS | TRANSITION,
            fade: false,
            grow: false,
            pressed: false,
        },
        // `icon` (`plain`, reads `corners*`, `ink` as tint, `font` for default size, Slide only).
        "icon" => PartRule {
            uses: PAD | SIZE | CORNERS | INK | FONT | WAYS | TRANSITION,
            fade: false,
            grow: false,
            pressed: false,
        },
        // Non-drawing built-in views ignore all look fields.
        "says" | "tap" | "tap_at" | "touch" | "tap_twice" | "hold" | "action" | "carry"
        | "takes" | "strokes" | "page" | "in_sight" | "clipped" => PartRule {
            uses: 0,
            fade: false,
            grow: false,
            pressed: false,
        },
        _ => return None,
    })
}

/// Where an ignored look field came from.
#[derive(Clone, Copy)]
enum Origin<'a> {
    /// Inline on the part call or inside an unnamed default `look part { .. }`.
    Direct,
    /// Named look (`look part.name { .. }`), applied at `use_span`.
    Named {
        look_name: &'a str,
        look_file: usize,
        use_span: Span,
    },
    /// Behaviour (`behavior Foo() { look { .. } }`), applied at `use_span`.
    Behavior {
        beh_name: &'a str,
        beh_file: usize,
        use_span: Span,
    },
}

struct Finding {
    file: usize,
    span: Span,
    message: String,
    fix: String,
    note: Option<(usize, Span, String)>,
}

/// Static `Motion` enum case (`0 = None, 1 = Fade, 2 = Slide, 3 = Grow`), when known without running.
fn static_motion(expr: &Expr) -> Option<&'static str> {
    match &expr.kind {
        ExprKind::Case { case: 1, .. } => Some("Fade"),
        ExprKind::Case { case: 3, .. } => Some("Grow"),
        _ => None,
    }
}

/// Collects every statically known `ExprKind::Look(owner, name)` reachable from `expr`.
fn known_looks<'a>(expr: &'a Expr, out: &mut Vec<(Id, &'a str, Span)>) {
    match &expr.kind {
        ExprKind::Look(owner, name) => out.push((*owner, name.as_str(), expr.span)),
        ExprKind::If {
            branches,
            otherwise,
        } => {
            for branch in branches {
                if let Some(value) = &branch.body.value {
                    known_looks(value, out);
                }
            }
            if let Some(block) = otherwise
                && let Some(value) = &block.value
            {
                known_looks(value, out);
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                if let Some(value) = &arm.body.value {
                    known_looks(value, out);
                }
            }
        }
        _ => {}
    }
}

impl Checker<'_> {
    /// Warns (`W11`) when a built-in part gets a look field that the engine ignores.
    pub(super) fn ignored_looks(&mut self) {
        let findings = self.collect_ignored_looks(false);
        for finding in findings {
            let err = self.error_in(
                finding.file,
                "W11",
                finding.span,
                finding.message,
                finding.fix,
            );
            if let Some((note_file, note_span, note_msg)) = finding.note {
                err.note(note_file, note_span, note_msg);
            }
        }
    }

    fn collect_ignored_looks(&self, include_language: bool) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mut seen: HashSet<(usize, usize, usize, String)> = HashSet::new();
        let has_app = self.files.iter().any(|f| f.from == From::App);
        let wanted = |from: From| {
            from == From::App
                || (!has_app && from == From::Plugin)
                || (include_language && from == From::Language)
        };

        // 1. Unnamed default looks (`look text { .. }` at top level or inside a theme).
        for decl in &self.decls {
            if !wanted(self.files[decl.file].from) {
                continue;
            }
            let file = decl.file;
            match &decl.kind {
                DeclKind::Look(look) if look.name.is_none() => {
                    self.check_default_look(file, look, &mut findings, &mut seen);
                }
                DeclKind::Theme { looks, .. } => {
                    for look in looks {
                        if look.name.is_none() {
                            self.check_default_look(file, look, &mut findings, &mut seen);
                        }
                    }
                }
                _ => {}
            }
        }

        // 2. Built-in part calls and `look { .. }` / behaviours inside built-in part bodies.
        for decl in &self.decls {
            if !wanted(self.files[decl.file].from) {
                continue;
            }
            let body = match &decl.kind {
                DeclKind::Screen(f) | DeclKind::View(f) | DeclKind::Behavior(f) => f.body.as_ref(),
                _ => None,
            };
            let Some(body) = body else { continue };
            self.scan_part_block(decl.file, &body.block, None, &mut findings, &mut seen);
        }

        findings
    }

    fn builtin_part_name(&self, id: Id) -> Option<&str> {
        let decl = &self.decls[id];
        if decl.file != self.language {
            return None;
        }
        let DeclKind::View(f) = &decl.kind else {
            return None;
        };
        f.body.is_none().then_some(decl.name.as_str())
    }

    fn check_default_look(
        &self,
        file: usize,
        look: &Look,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        let Some(part_id) = look.part else { return };
        let Some(part_name) = self.builtin_part_name(part_id) else {
            return;
        };
        // `look phone { .. }` can apply to a `phone` holder, so use the more permissive rule.
        let holds = part_name == "phone";
        let Some(rule) = part_rule(part_name, holds) else {
            return;
        };
        self.check_entries(
            file,
            part_name,
            rule,
            &look.entries,
            false,
            Origin::Direct,
            findings,
            seen,
        );
        if (rule.uses & SHRINK_TO) != 0
            && let Some(span) = self.entries_field_span(&look.entries, "shrink_to")
            && !self.entries_limit_shrink(&look.entries)
        {
            self.warn_unbounded_shrink(file, part_name, span, Origin::Direct, findings, seen);
        }
    }

    fn scan_part_block(
        &self,
        file: usize,
        block: &Block,
        enclosing: Option<(&str, PartRule)>,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        for stmt in &block.statements {
            match &stmt.kind {
                StmtKind::Look(look) => {
                    if let Some((part_name, rule)) = enclosing {
                        self.check_entries(
                            file,
                            part_name,
                            rule,
                            &look.entries,
                            false,
                            Origin::Direct,
                            findings,
                            seen,
                        );
                    }
                }
                StmtKind::Expr { value, handler } => {
                    self.scan_part_expr(file, value, enclosing, findings, seen);
                    if let Some(Handler {
                        kind: HandlerKind::Block { body, .. },
                        ..
                    }) = handler
                    {
                        self.scan_part_block(file, body, enclosing, findings, seen);
                    }
                }
                StmtKind::For { over, body, .. } => {
                    self.scan_part_expr(file, over, None, findings, seen);
                    self.scan_part_block(file, body, enclosing, findings, seen);
                }
                StmtKind::While { condition, body } => {
                    self.scan_part_expr(file, condition, None, findings, seen);
                    self.scan_part_block(file, body, enclosing, findings, seen);
                }
                StmtKind::Let { value, handler, .. } | StmtKind::Set { value, handler, .. } => {
                    self.scan_part_expr(file, value, None, findings, seen);
                    if let Some(Handler {
                        kind: HandlerKind::Block { body, .. },
                        ..
                    }) = handler
                    {
                        self.scan_part_block(file, body, None, findings, seen);
                    }
                }
                StmtKind::State { value, restart, .. } => {
                    self.scan_part_expr(file, value, None, findings, seen);
                    if let Some(restart) = restart {
                        self.scan_part_expr(file, restart, None, findings, seen);
                    }
                }
                StmtKind::On { body, .. } => {
                    self.scan_part_block(file, body, None, findings, seen);
                }
                _ => {}
            }
        }
        if let Some(value) = &block.value {
            self.scan_part_expr(file, value, enclosing, findings, seen);
        }
    }

    fn scan_part_expr(
        &self,
        file: usize,
        expr: &Expr,
        enclosing: Option<(&str, PartRule)>,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        match &expr.kind {
            ExprKind::Call(call) => {
                let mut inner_enclosing = None;
                if let Target::Decl(id) = call.to {
                    if let Some(part_name) = self.builtin_part_name(id) {
                        let holds = part_name == "phone"
                            && call.inputs.get(1).and_then(Option::as_ref).is_some();
                        if let Some(rule) = part_rule(part_name, holds) {
                            self.check_part_call(file, part_name, rule, call, findings, seen);
                            inner_enclosing = Some((part_name, rule));
                        }
                    } else if let DeclKind::Behavior(beh) = &self.decls[id].kind
                        && let Some((part_name, rule)) = enclosing
                        && let Some(body) = &beh.body
                    {
                        let beh_name = self.decls[id].name.as_str();
                        let beh_file = self.decls[id].file;
                        self.check_behavior_looks(
                            file,
                            part_name,
                            rule,
                            &body.block,
                            beh_name,
                            beh_file,
                            expr.span,
                            findings,
                            seen,
                        );
                    }
                }
                for input in call.inputs.iter().flatten() {
                    if let ExprKind::Small { body, .. } = &input.kind {
                        let next = if input.ty == Type::View {
                            inner_enclosing
                        } else {
                            None
                        };
                        self.scan_part_block(file, body, next, findings, seen);
                    } else {
                        self.scan_part_expr(file, input, None, findings, seen);
                    }
                }
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                for branch in branches {
                    self.scan_part_block(file, &branch.body, enclosing, findings, seen);
                }
                if let Some(block) = otherwise {
                    self.scan_part_block(file, block, enclosing, findings, seen);
                }
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    self.scan_part_block(file, &arm.body, enclosing, findings, seen);
                }
            }
            ExprKind::Small { body, .. } => {
                self.scan_part_block(file, body, None, findings, seen);
            }
            _ => {}
        }
    }

    fn check_part_call(
        &self,
        file: usize,
        part_name: &str,
        rule: PartRule,
        call: &Call,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        // Inline look arguments (`text("Hi", corners: 8)`).
        for (field_idx, value) in &call.looks {
            self.check_field(
                file,
                part_name,
                rule,
                *field_idx,
                value,
                false,
                Origin::Direct,
                findings,
                seen,
            );
        }

        // Named looks (`text("Hi", .chip)` or `if ok { .a } else { .b }`).
        if let Some(look_expr) = &call.look {
            let mut targets = Vec::new();
            known_looks(look_expr, &mut targets);
            for (owner_id, name, use_span) in targets {
                let look_display = format!("{}.{name}", self.decls[owner_id].name);
                for decl in &self.decls {
                    let look_file = decl.file;
                    match &decl.kind {
                        DeclKind::Look(look)
                            if look.part == Some(owner_id)
                                && look.name.as_deref() == Some(name) =>
                        {
                            self.check_entries(
                                file,
                                part_name,
                                rule,
                                &look.entries,
                                false,
                                Origin::Named {
                                    look_name: &look_display,
                                    look_file,
                                    use_span,
                                },
                                findings,
                                seen,
                            );
                        }
                        DeclKind::Theme { looks, .. } => {
                            for look in looks {
                                if look.part == Some(owner_id) && look.name.as_deref() == Some(name)
                                {
                                    self.check_entries(
                                        file,
                                        part_name,
                                        rule,
                                        &look.entries,
                                        false,
                                        Origin::Named {
                                            look_name: &look_display,
                                            look_file,
                                            use_span,
                                        },
                                        findings,
                                        seen,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if (rule.uses & SHRINK_TO) != 0 {
            self.check_call_shrink(file, part_name, call, findings, seen);
        }
    }

    fn look_field_name(&self, field: usize) -> Option<String> {
        self.fields(self.known.look)
            .get(field)
            .map(|item| item.name.clone())
    }

    fn is_shrink_bound_field(&self, field: usize, value: &Expr) -> bool {
        match self.look_field_name(field).as_deref() {
            Some("lines" | "most_height") => true,
            Some("height") => !matches!(value.kind, ExprKind::Case { case: 1 | 2, .. }),
            _ => false,
        }
    }

    fn entries_field_span(&self, entries: &[Entry], target: &str) -> Option<Span> {
        for entry in entries {
            match entry {
                Entry::Value(field, value)
                    if self.look_field_name(*field).as_deref() == Some(target) =>
                {
                    return Some(value.span);
                }
                Entry::When(_, inner) => {
                    if let Some(span) = self.entries_field_span(inner, target) {
                        return Some(span);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn entries_limit_shrink(&self, entries: &[Entry]) -> bool {
        for entry in entries {
            match entry {
                Entry::Value(field, value) if self.is_shrink_bound_field(*field, value) => {
                    return true;
                }
                Entry::When(_, inner) if self.entries_limit_shrink(inner) => return true,
                _ => {}
            }
        }
        false
    }

    fn part_default_limits_shrink(&self, part_name: &str) -> bool {
        for decl in &self.decls {
            match &decl.kind {
                DeclKind::Look(look)
                    if look.name.is_none()
                        && look.part.and_then(|id| self.builtin_part_name(id))
                            == Some(part_name)
                        && self.entries_limit_shrink(&look.entries) =>
                {
                    return true;
                }
                DeclKind::Theme { looks, .. } => {
                    for look in looks {
                        if look.name.is_none()
                            && look.part.and_then(|id| self.builtin_part_name(id))
                                == Some(part_name)
                            && self.entries_limit_shrink(&look.entries)
                        {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn check_call_shrink(
        &self,
        file: usize,
        part_name: &str,
        call: &Call,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        let mut bounded = call
            .looks
            .iter()
            .any(|(field, value)| self.is_shrink_bound_field(*field, value))
            || self.part_default_limits_shrink(part_name);
        let inline_shrink = call
            .looks
            .iter()
            .find(|(field, _)| self.look_field_name(*field).as_deref() == Some("shrink_to"))
            .map(|(_, value)| value.span);

        let mut named_shrinks: Vec<(String, usize, Span, Span)> = Vec::new();
        if let Some(look_expr) = &call.look {
            let mut targets = Vec::new();
            known_looks(look_expr, &mut targets);
            for (owner_id, name, use_span) in targets {
                let look_display = format!("{}.{name}", self.decls[owner_id].name);
                for decl in &self.decls {
                    let look_file = decl.file;
                    let check_look = |look: &Look, bounded: &mut bool, out: &mut Vec<_>| {
                        if look.part == Some(owner_id) && look.name.as_deref() == Some(name) {
                            if self.entries_limit_shrink(&look.entries) {
                                *bounded = true;
                            }
                            if let Some(span) = self.entries_field_span(&look.entries, "shrink_to")
                            {
                                out.push((look_display.clone(), look_file, span, use_span));
                            }
                        }
                    };
                    match &decl.kind {
                        DeclKind::Look(look) => check_look(look, &mut bounded, &mut named_shrinks),
                        DeclKind::Theme { looks, .. } => {
                            for look in looks {
                                check_look(look, &mut bounded, &mut named_shrinks);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if bounded {
            return;
        }
        if let Some(span) = inline_shrink {
            self.warn_unbounded_shrink(file, part_name, span, Origin::Direct, findings, seen);
        }
        for (look_name, look_file, val_span, use_span) in &named_shrinks {
            self.warn_unbounded_shrink(
                file,
                part_name,
                *val_span,
                Origin::Named {
                    look_name,
                    look_file: *look_file,
                    use_span: *use_span,
                },
                findings,
                seen,
            );
        }
    }

    fn warn_unbounded_shrink(
        &self,
        file: usize,
        part_name: &str,
        value_span: Span,
        origin: Origin<'_>,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        let (span, note) = target_span(origin, value_span, "shrink_to");
        let key = (file, span.start, span.end, "shrink_to_bound".to_string());
        if !seen.insert(key) {
            return;
        }
        let message = match origin {
            Origin::Direct => {
                format!(
                    "`shrink_to` on `{part_name}` does nothing without `lines` or a fixed `height`"
                )
            }
            Origin::Named { look_name, .. } => format!(
                "`shrink_to` in `{look_name}` on `{part_name}` does nothing without `lines` or a fixed `height`"
            ),
            Origin::Behavior { beh_name, .. } => format!(
                "`shrink_to` from `{beh_name}` on `{part_name}` does nothing without `lines` or a fixed `height`"
            ),
        };
        findings.push(Finding {
            file,
            span,
            message,
            fix: "add `lines` or a fixed `height`, or leave `shrink_to` out".to_string(),
            note,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn check_behavior_looks(
        &self,
        file: usize,
        part_name: &str,
        rule: PartRule,
        block: &Block,
        beh_name: &str,
        beh_file: usize,
        use_span: Span,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        for stmt in &block.statements {
            match &stmt.kind {
                StmtKind::Look(look) => {
                    self.check_entries(
                        file,
                        part_name,
                        rule,
                        &look.entries,
                        false,
                        Origin::Behavior {
                            beh_name,
                            beh_file,
                            use_span,
                        },
                        findings,
                        seen,
                    );
                }
                StmtKind::Expr {
                    value:
                        Expr {
                            kind:
                                ExprKind::If {
                                    branches,
                                    otherwise,
                                },
                            ..
                        },
                    ..
                } => {
                    for branch in branches {
                        self.check_behavior_looks(
                            file,
                            part_name,
                            rule,
                            &branch.body,
                            beh_name,
                            beh_file,
                            use_span,
                            findings,
                            seen,
                        );
                    }
                    if let Some(other) = otherwise {
                        self.check_behavior_looks(
                            file, part_name, rule, other, beh_name, beh_file, use_span, findings,
                            seen,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_entries(
        &self,
        file: usize,
        part_name: &str,
        rule: PartRule,
        entries: &[Entry],
        in_pressed: bool,
        origin: Origin<'_>,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        for entry in entries {
            match entry {
                Entry::Value(field_idx, value) => {
                    self.check_field(
                        file, part_name, rule, *field_idx, value, in_pressed, origin, findings,
                        seen,
                    );
                }
                Entry::When(when, inner) => {
                    if when == "pressed" && !rule.pressed {
                        if let Some(first_span) = first_entry_span(inner) {
                            let (span, note) = match origin {
                                Origin::Direct => (first_span, None),
                                Origin::Named {
                                    look_file,
                                    use_span,
                                    ..
                                } => (
                                    use_span,
                                    Some((
                                        look_file,
                                        first_span,
                                        "`pressed` is set here".to_string(),
                                    )),
                                ),
                                Origin::Behavior {
                                    beh_file, use_span, ..
                                } => (
                                    use_span,
                                    Some((
                                        beh_file,
                                        first_span,
                                        "`pressed` is set here".to_string(),
                                    )),
                                ),
                            };
                            let key = (file, span.start, span.end, "pressed".to_string());
                            if seen.insert(key) {
                                let message = match origin {
                                    Origin::Direct => {
                                        format!("`pressed` does nothing on a `{part_name}`")
                                    }
                                    Origin::Named { look_name, .. } => format!(
                                        "`pressed` in `{look_name}` does nothing on a `{part_name}`"
                                    ),
                                    Origin::Behavior { beh_name, .. } => format!(
                                        "`pressed` from `{beh_name}` does nothing on a `{part_name}`"
                                    ),
                                };
                                findings.push(Finding {
                                    file,
                                    span,
                                    message,
                                    fix: "put it into a `row` or `box` with this look".to_string(),
                                    note,
                                });
                            }
                        }
                        continue;
                    }
                    self.check_entries(
                        file,
                        part_name,
                        rule,
                        inner,
                        in_pressed || when == "pressed",
                        origin,
                        findings,
                        seen,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_field(
        &self,
        file: usize,
        part_name: &str,
        rule: PartRule,
        field_idx: usize,
        value: &Expr,
        in_pressed: bool,
        origin: Origin<'_>,
        findings: &mut Vec<Finding>,
        seen: &mut HashSet<(usize, usize, usize, String)>,
    ) {
        let look_fields = self.fields(self.known.look);
        let Some(field) = look_fields.get(field_idx) else {
            return;
        };
        let field_name = field.name.as_str();
        let group = field_group(field_name);
        if group == 0 {
            return;
        }

        // Case 1: field inside `pressed { .. }` on a box part, where only `PRESSED_FIELDS` change.
        if in_pressed && rule.pressed && (group & PRESSED_FIELDS) == 0 {
            let (span, note) = target_span(origin, value.span, field_name);
            let key = (file, span.start, span.end, format!("pressed:{field_name}"));
            if seen.insert(key) {
                let message = match origin {
                    Origin::Direct => {
                        format!("`{field_name}` in `pressed` does nothing on a `{part_name}`")
                    }
                    Origin::Named { look_name, .. } => format!(
                        "`{field_name}` in `pressed` of `{look_name}` does nothing on a `{part_name}`"
                    ),
                    Origin::Behavior { beh_name, .. } => format!(
                        "`{field_name}` in `pressed` of `{beh_name}` does nothing on a `{part_name}`"
                    ),
                };
                findings.push(Finding {
                    file,
                    span,
                    message,
                    fix: "`pressed` only changes `opacity`, `scale`, `fill`, `corners`, `move_x`, `move_y` and `rotate`".to_string(),
                    note,
                });
            }
            return;
        }

        // Case 2: field completely ignored by this part.
        if (rule.uses & group) == 0 {
            let (span, note) = target_span(origin, value.span, field_name);
            let key = (file, span.start, span.end, field_name.to_string());
            if seen.insert(key) {
                let message = match origin {
                    Origin::Direct => format!("`{field_name}` does nothing on a `{part_name}`"),
                    Origin::Named { look_name, .. } => {
                        format!("`{field_name}` in `{look_name}` does nothing on a `{part_name}`")
                    }
                    Origin::Behavior { beh_name, .. } => {
                        format!("`{field_name}` from `{beh_name}` does nothing on a `{part_name}`")
                    }
                };
                let fix = ignored_fix(part_name, field_name, group);
                findings.push(Finding {
                    file,
                    span,
                    message,
                    fix,
                    note,
                });
            }
            return;
        }

        // Case 3: `enter` / `exit` with statically known `.Fade` or `.Grow` on a part that ignores that motion.
        if group == WAYS
            && let Some(motion) = static_motion(value)
            && ((motion == "Fade" && !rule.fade) || (motion == "Grow" && !rule.grow))
        {
            let (span, note) = target_span(origin, value.span, field_name);
            let key = (file, span.start, span.end, format!("{field_name}:{motion}"));
            if seen.insert(key) {
                let message = match origin {
                    Origin::Direct => {
                        format!("`{field_name}: .{motion}` does nothing on a `{part_name}`")
                    }
                    Origin::Named { look_name, .. } => format!(
                        "`{field_name}: .{motion}` in `{look_name}` does nothing on a `{part_name}`"
                    ),
                    Origin::Behavior { beh_name, .. } => format!(
                        "`{field_name}: .{motion}` from `{beh_name}` does nothing on a `{part_name}`"
                    ),
                };
                let fix = if rule.fade {
                    "put it into a `box` with this look, or use `.Fade` or `.Slide`".to_string()
                } else {
                    "put it into a `box` with this look, or use `.Slide`".to_string()
                };
                findings.push(Finding {
                    file,
                    span,
                    message,
                    fix,
                    note,
                });
            }
        }
    }
}

fn target_span(
    origin: Origin<'_>,
    value_span: Span,
    field_name: &str,
) -> (Span, Option<(usize, Span, String)>) {
    match origin {
        Origin::Direct => (value_span, None),
        Origin::Named {
            look_file,
            use_span,
            ..
        } => (
            use_span,
            Some((look_file, value_span, format!("`{field_name}` is set here"))),
        ),
        Origin::Behavior {
            beh_file, use_span, ..
        } => (
            use_span,
            Some((beh_file, value_span, format!("`{field_name}` is set here"))),
        ),
    }
}

fn first_entry_span(entries: &[Entry]) -> Option<Span> {
    for entry in entries {
        match entry {
            Entry::Value(_, value) => return Some(value.span),
            Entry::When(_, inner) => {
                if let Some(span) = first_entry_span(inner) {
                    return Some(span);
                }
            }
        }
    }
    None
}

fn ignored_fix(part_name: &str, field_name: &str, group: u32) -> String {
    if (group & BOX_VISUAL) != 0 {
        return "put it into a `row` or `box` with this look".to_string();
    }
    if (group & (TEXT_ALIGN | LINES)) != 0 {
        if part_name == "input" {
            return "leave `text_align` out; `input` aligns to the start".to_string();
        }
        return format!("set `{field_name}` on the `text` inside instead, or leave it out");
    }
    if (group & (FONT | LETTERS)) != 0 && matches!(part_name, "above" | "themed") {
        return format!("set `{field_name}` on a part inside instead, or leave it out");
    }
    if (group & LETTER_DECOR) != 0 && part_name == "input" {
        return format!("leave `{field_name}` out; `input` doesn't draw lines through letters");
    }
    format!("leave `{field_name}` out")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{Checker, LANGUAGE, Source};
    use crate::read;
    use std::rc::Rc;

    #[test]
    fn every_look_field_has_a_group() {
        use drip_code::told::{FIELDS, is_look};
        for field in FIELDS.iter().filter(|it| is_look(it.id)) {
            let field = field.name;
            assert_ne!(
                field_group(field),
                0,
                "LOOK field `{field}` missing from field_group"
            );
        }
    }

    #[test]
    fn language_drip_has_no_ignored_looks() {
        let sources = [Source {
            name: "app",
            text: "",
            plugin: false,
        }];
        let trees: Vec<Rc<crate::Read>> = sources
            .iter()
            .map(|s| Rc::new(read(s.text)))
            .chain(std::iter::once(Rc::new(read(LANGUAGE))))
            .collect();
        let mut checker = Checker::new(&sources, &[], &trees);
        checker.run();
        let findings = checker.collect_ignored_looks(true);
        assert!(
            findings.is_empty(),
            "language.drip has W11 findings: {:?}",
            findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
    }
}
