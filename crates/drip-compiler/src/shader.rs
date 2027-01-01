//! Validates shader functions and translates them strictly from [`crate::typed`] to AGSL.
//!
//! No text or identifier from the app's source ever enters the generated AGSL: functions, locals and
//! uniforms use synthetic names (`_f0`, `_v0`, `_u0`).

use crate::error::{Error, Note, Span};
use crate::tree::{Binary, Unary};
use crate::typed::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Maximum static per-pixel steps allowed for one shader.
pub const MAX_STEPS: usize = 512;
/// Maximum iteration count for a single fixed `for i in a..b` loop in a shader.
pub const MAX_LOOP: i64 = 64;
/// Maximum helper function call nesting depth in a shader.
pub const MAX_DEPTH: usize = 8;
/// Maximum number of explicit (non-coordinate) uniforms for one shader.
pub const MAX_UNIFORMS: usize = 32;
/// Maximum size in bytes of generated AGSL for one shader.
pub const MAX_AGSL_BYTES: usize = 16_384;

/// Built-in coordinate and size parameter names filled in automatically per pixel.
pub const AUTO_PARAMS: [&str; 6] = ["x", "y", "u", "v", "width", "height"];

pub fn is_auto_param(name: &str) -> bool {
    AUTO_PARAMS.contains(&name)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum STy {
    Num,
    Int,
    Bool,
    Color,
}

impl STy {
    fn agsl(self) -> &'static str {
        match self {
            STy::Num => "float",
            STy::Int => "int",
            STy::Bool => "bool",
            STy::Color => "float4",
        }
    }

    fn zero(self) -> &'static str {
        match self {
            STy::Num => "0.0",
            STy::Int => "0",
            STy::Bool => "false",
            STy::Color => "float4(0.0)",
        }
    }
}

/// Optional AGSL helper flags so tiny shaders emit only the helpers they use.
#[derive(Default)]
struct Helpers {
    idiv: bool,
    irem: bool,
    fdiv: bool,
    fmod: bool,
    iabs: bool,
    imin: bool,
    imax: bool,
    toint: bool,
    round: bool,
    ceil: bool,
    sqrt: bool,
    clamp: bool,
    smooth: bool,
    atan2: bool,
    sin: bool,
    cos: bool,
    ln: bool,
    rgba: bool,
    blend: bool,
    walpha: bool,
}

#[derive(Clone, Copy)]
enum Builtin {
    Min,
    Max,
    Abs,
    Floor,
    Ceil,
    Round,
    Div,
    Sin,
    Cos,
    Sqrt,
    Ln,
    Clamp,
    Mix,
    Smoothstep,
    Fract,
    Atan2,
    Rgba,
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
    WithAlpha,
    Blend,
}

impl Builtin {
    fn steps(self) -> usize {
        match self {
            Builtin::Sqrt | Builtin::Sin | Builtin::Cos | Builtin::Ln | Builtin::Atan2 => 4,
            Builtin::Smoothstep | Builtin::Blend => 2,
            _ => 1,
        }
    }
}

struct CompiledFn {
    index: usize,
    steps: usize,
    agsl: String,
}

struct Translator<'a> {
    decls: &'a [Decl],
    language: usize,
    color_id: Id,
    rgb_id: Id,
    errors: Vec<Error>,
    /// Currently active recursion stack during compilation.
    visiting: Vec<Id>,
    /// Already validated & translated functions (topological order in `order`).
    compiled: HashMap<Id, CompiledFn>,
    order: Vec<Id>,
    helpers: Helpers,
    has_sample: bool,
}

/// Validates and translates all referenced shader functions, returning `(agsl_by_fn, errors)`.
pub(crate) fn compile_all(
    decls: &[Decl],
    language: usize,
    color_id: Id,
    rgb_id: Id,
    uses: &[(Id, usize, Span)],
) -> (HashMap<Id, String>, Vec<Error>) {
    let mut shaders = HashMap::new();
    let mut errors = Vec::new();
    let mut seen_roots = HashSet::new();

    for &(root_id, call_file, call_span) in uses {
        if !seen_roots.insert(root_id) {
            continue;
        }
        let mut tr = Translator {
            decls,
            language,
            color_id,
            rgb_id,
            errors: Vec::new(),
            visiting: Vec::new(),
            compiled: HashMap::new(),
            order: Vec::new(),
            helpers: Helpers::default(),
            has_sample: false,
        };
        if let Some(agsl) = tr.compile_root(root_id, call_file, call_span) {
            if agsl.len() > MAX_AGSL_BYTES {
                tr.err_with_call(
                    root_id,
                    decls[root_id].span,
                    format!(
                        "Shader `{}` produces {} bytes of AGSL, over the {} byte limit",
                        decls[root_id].name,
                        agsl.len(),
                        MAX_AGSL_BYTES
                    ),
                    "simplify the shader function or unroll fewer loop steps",
                    call_file,
                    call_span,
                );
            } else if tr.errors.is_empty() {
                shaders.insert(root_id, agsl);
            }
        }
        errors.extend(tr.errors);
    }

    (shaders, errors)
}

impl<'a> Translator<'a> {
    fn sty(&self, ty: &Type) -> Option<STy> {
        match ty {
            Type::Num => Some(STy::Num),
            Type::Int => Some(STy::Int),
            Type::Bool => Some(STy::Bool),
            Type::Named(id, of)
                if (*id == self.color_id || *id == self.rgb_id) && of.is_empty() =>
            {
                Some(STy::Color)
            }
            _ => None,
        }
    }

    fn builtin(&self, id: Id) -> Option<Builtin> {
        let decl = &self.decls[id];
        if decl.file != self.language {
            return None;
        }
        Some(match decl.name.as_str() {
            "min" => Builtin::Min,
            "max" => Builtin::Max,
            "abs" => Builtin::Abs,
            "floor" => Builtin::Floor,
            "ceil" => Builtin::Ceil,
            "round" => Builtin::Round,
            "div" => Builtin::Div,
            "sin" => Builtin::Sin,
            "cos" => Builtin::Cos,
            "sqrt" => Builtin::Sqrt,
            "ln" => Builtin::Ln,
            "clamp" => Builtin::Clamp,
            "mix" => Builtin::Mix,
            "smoothstep" => Builtin::Smoothstep,
            "fract" => Builtin::Fract,
            "atan2" => Builtin::Atan2,
            "rgba" => Builtin::Rgba,
            "rgb" => Builtin::Rgb,
            "red" => Builtin::Red,
            "green" => Builtin::Green,
            "blue" => Builtin::Blue,
            "alpha" => Builtin::Alpha,
            "with_alpha" => Builtin::WithAlpha,
            "blend" => Builtin::Blend,
            _ => return None,
        })
    }

    fn err_with_call(
        &mut self,
        fn_id: Id,
        span: Span,
        message: impl Into<String>,
        fix: &str,
        call_file: usize,
        call_span: Span,
    ) {
        let file = self.decls[fn_id].file;
        let mut notes = Vec::new();
        if !(file == call_file && span == call_span) {
            notes.push(Note {
                file: call_file,
                span: call_span,
                message: "used as a shader here".into(),
            });
        }
        self.errors.push(Error {
            code: "E092".into(),
            warning: false,
            file,
            span,
            message: message.into(),
            fix: (!fix.is_empty()).then(|| fix.to_string()),
            edits: vec![],
            notes,
        });
    }

    fn compile_root(&mut self, root_id: Id, call_file: usize, call_span: Span) -> Option<String> {
        let root_steps = self.compile_fn(root_id, 0, call_file, call_span)?;
        if root_steps > MAX_STEPS {
            self.err_with_call(
                root_id,
                self.decls[root_id].span,
                format!(
                    "Shader `{}` takes up to {root_steps} steps per pixel, over the limit of {MAX_STEPS}",
                    self.decls[root_id].name
                ),
                "use fewer loop iterations or simpler math",
                call_file,
                call_span,
            );
            return None;
        }
        if !self.errors.is_empty() {
            return None;
        }

        let DeclKind::Fn(func) = &self.decls[root_id].kind else {
            return None;
        };

        let mut out = String::new();
        if self.has_sample {
            out.push_str("uniform shader _in;\n");
        }
        out.push_str("uniform float2 _sz;\n");
        out.push_str("uniform float2 _org;\n");
        out.push_str("uniform float _unit;\n");
        out.push_str("uniform float _rtl;\n");

        // User uniforms in declaration order of non-auto inputs.
        let mut uniform_decls = Vec::new();
        let mut u_idx = 0usize;
        for input in func.inputs.iter() {
            if is_auto_param(&input.name) || input.name == "sample" {
                continue;
            }
            let sty = self.sty(&input.ty)?;
            let decl_ty = match sty {
                STy::Num | STy::Bool => "float",
                STy::Int => "int",
                STy::Color => "float4",
            };
            let _ = writeln!(out, "uniform {decl_ty} _u{u_idx};");
            uniform_decls.push((input.name.as_str(), sty, u_idx));
            u_idx += 1;
        }

        // Always emit _c01 for safe NaN-free [0, 1] clamping at output.
        out.push_str("float _c01(float v) { return (v == v) ? clamp(v, 0.0, 1.0) : 0.0; }\n");
        if self.has_sample {
            out.push_str(
                "float4 _sample(float _sx, float _sy) {\n\
                 \x20 float _sc = max(_unit, 0.001);\n\
                 \x20 float _px = _org.x + ((_rtl > 0.5) ? (_sz.x - _sx * _sc) : (_sx * _sc));\n\
                 \x20 float _py = _org.y + _sy * _sc;\n\
                 \x20 float4 _c = float4(_in.eval(float2(_px, _py)));\n\
                 \x20 float _a = _c01(_c.a);\n\
                 \x20 return (_a > 0.0001) ? float4(_c01(_c.r / _a), _c01(_c.g / _a), _c01(_c.b / _a), _a) : float4(0.0);\n\
                 }\n",
            );
        }
        self.emit_helpers(&mut out);

        // Emit compiled functions in topological order (callees before callers).
        for &id in &self.order {
            out.push_str(&self.compiled[&id].agsl);
            out.push('\n');
        }

        // Emit `half4 main(float2 _p)` wiring coordinates, uniforms and premultiplied output.
        let root_fn_idx = self.compiled[&root_id].index;
        out.push_str("half4 main(float2 _p) {\n");
        out.push_str("  float2 _l = _p - _org;\n");
        out.push_str("  if (_rtl > 0.5) { _l.x = _sz.x - _l.x; }\n");
        out.push_str("  float _sc = max(_unit, 0.001);\n");
        out.push_str("  float _w = max(_sz.x / _sc, 0.0);\n");
        out.push_str("  float _h = max(_sz.y / _sc, 0.0);\n");
        out.push_str("  float _x = _l.x / _sc;\n");
        out.push_str("  float _y = _l.y / _sc;\n");
        out.push_str("  float _u = (_sz.x > 0.0) ? (_l.x / _sz.x) : 0.0;\n");
        out.push_str("  float _v = (_sz.y > 0.0) ? (_l.y / _sz.y) : 0.0;\n");

        let mut call_args = Vec::with_capacity(func.inputs.len());
        let mut next_u = 0usize;
        for input in func.inputs.iter() {
            match input.name.as_str() {
                "sample" => continue,
                "x" => call_args.push("_x".to_string()),
                "y" => call_args.push("_y".to_string()),
                "u" => call_args.push("_u".to_string()),
                "v" => call_args.push("_v".to_string()),
                "width" => call_args.push("_w".to_string()),
                "height" => call_args.push("_h".to_string()),
                _ => {
                    let sty = self.sty(&input.ty)?;
                    let expr = match sty {
                        STy::Bool => format!("(_u{next_u} > 0.5)"),
                        _ => format!("_u{next_u}"),
                    };
                    call_args.push(expr);
                    next_u += 1;
                }
            }
        }
        let _ = writeln!(
            out,
            "  float4 _r = _f{root_fn_idx}({});",
            call_args.join(", ")
        );
        out.push_str("  float _ra = _c01(_r.a);\n");
        out.push_str("  return half4(half(_c01(_r.r) * _ra), half(_c01(_r.g) * _ra), half(_c01(_r.b) * _ra), half(_ra));\n");
        out.push_str("}\n");

        Some(out)
    }

    fn emit_helpers(&self, out: &mut String) {
        let h = &self.helpers;
        if h.idiv || h.irem {
            out.push_str(
                "int _idiv(int a, int b) {\n\
                 \x20 if (b == 0) return 0;\n\
                 \x20 if (a == (-2147483647 - 1) && b == -1) return 2147483647;\n\
                 \x20 int d = (b == 0) ? 1 : b;\n\
                 \x20 int q = a / d;\n\
                 \x20 int r = a - q * d;\n\
                 \x20 if (r != 0 && ((r < 0) != (d < 0))) q -= 1;\n\
                 \x20 return q;\n\
                 }\n",
            );
        }
        if h.irem {
            out.push_str(
                "int _irem(int a, int b) {\n\
                 \x20 if (b == 0) return 0;\n\
                 \x20 if (a == (-2147483647 - 1) && b == -1) return 0;\n\
                 \x20 return a - _idiv(a, b) * b;\n\
                 }\n",
            );
        }
        if h.fdiv {
            out.push_str(
                "float _fdiv(float a, float b) {\n\
                 \x20 if (b == 0.0) return (a == 0.0) ? 0.0 : ((a > 0.0) ? 3.4e38 : -3.4e38);\n\
                 \x20 float d = (b == 0.0) ? 1.0 : b;\n\
                 \x20 return a / d;\n\
                 }\n",
            );
        }
        if h.fmod {
            out.push_str(
                "float _fmod(float a, float b) {\n\
                 \x20 if (b == 0.0) return 0.0;\n\
                 \x20 float d = (b == 0.0) ? 1.0 : b;\n\
                 \x20 return mod(a, d);\n\
                 }\n",
            );
        }
        if h.iabs {
            out.push_str("int _iabs(int x) { return (x < 0) ? -x : x; }\n");
        }
        if h.imin {
            out.push_str("int _imin(int a, int b) { return (a < b) ? a : b; }\n");
        }
        if h.imax {
            out.push_str("int _imax(int a, int b) { return (a > b) ? a : b; }\n");
        }
        if h.toint {
            out.push_str("int _toint(float n) { if (!(n == n)) return 0; return int(floor(clamp(n, -2147483520.0, 2147483520.0))); }\n");
        }
        if h.ceil {
            out.push_str("int _ceil(float n) { if (!(n == n)) return 0; return int(ceil(clamp(n, -2147483520.0, 2147483520.0))); }\n");
        }
        if h.round {
            out.push_str(
                "int _round(float n) {\n\
                 \x20 if (!(n == n)) return 0;\n\
                 \x20 float c = clamp(n, -2147483520.0, 2147483520.0);\n\
                 \x20 float d = floor(c);\n\
                 \x20 float o = c - d;\n\
                 \x20 if (o > 0.5 || (o == 0.5 && c > 0.0)) return int(d) + 1;\n\
                 \x20 return int(d);\n\
                 }\n",
            );
        }
        if h.sqrt {
            out.push_str("float _sqrt(float x) { return (x > 0.0) ? sqrt(x) : 0.0; }\n");
        }
        if h.ln {
            out.push_str("float _ln(float x) { return (x > 0.0) ? log(x) : 0.0; }\n");
        }
        if h.clamp {
            out.push_str("float _clamp(float x, float lo, float hi) { float a = min(lo, hi); float b = max(lo, hi); return (x == x) ? clamp(x, a, b) : a; }\n");
        }
        if h.smooth {
            out.push_str("float _smooth(float a, float b, float x) { if (a == b) return (x < a) ? 0.0 : 1.0; float t = _c01((x - a) / (b - a)); return t * t * (3.0 - 2.0 * t); }\n");
        }
        if h.atan2 {
            out.push_str("float _atan2(float y, float x) { return (x == 0.0 && y == 0.0) ? 0.0 : atan(y, x); }\n");
        }
        if h.sin {
            out.push_str(
                "float _sin(float x) { return (x == x && abs(x) < 1e20) ? sin(x) : 0.0; }\n",
            );
        }
        if h.cos {
            out.push_str(
                "float _cos(float x) { return (x == x && abs(x) < 1e20) ? cos(x) : 0.0; }\n",
            );
        }
        if h.rgba {
            out.push_str("float4 _rgba(float r, float g, float b, float a) { return float4(_c01(r), _c01(g), _c01(b), _c01(a)); }\n");
        }
        if h.blend {
            out.push_str(
                "float4 _blend(float4 a, float4 b, float t) { return mix(a, b, _c01(t)); }\n",
            );
        }
        if h.walpha {
            out.push_str("float4 _walpha(float4 c, float a) { return float4(c.rgb, _c01(a)); }\n");
        }
    }

    fn compile_fn(
        &mut self,
        fn_id: Id,
        depth: usize,
        call_file: usize,
        call_span: Span,
    ) -> Option<usize> {
        if let Some(done) = self.compiled.get(&fn_id) {
            return Some(done.steps);
        }
        if self.visiting.contains(&fn_id) {
            self.err_with_call(
                fn_id,
                self.decls[fn_id].span,
                format!(
                    "Shader function `{}` calls itself, which shaders don't allow",
                    self.decls[fn_id].name
                ),
                "use a fixed `for i in 0..N` loop instead of recursion",
                call_file,
                call_span,
            );
            return None;
        }
        if depth > MAX_DEPTH {
            self.err_with_call(
                fn_id,
                self.decls[fn_id].span,
                format!(
                    "Shader helper calls go deeper than {MAX_DEPTH} levels at `{}`",
                    self.decls[fn_id].name
                ),
                "flatten helper calls in the shader",
                call_file,
                call_span,
            );
            return None;
        }
        let decl = &self.decls[fn_id];
        let DeclKind::Fn(func) = &decl.kind else {
            self.err_with_call(
                fn_id,
                decl.span,
                format!("`{}` can't be called inside a shader", decl.name),
                "call only pure functions of numbers, bools and colours",
                call_file,
                call_span,
            );
            return None;
        };
        if !func.generics.is_empty() || decl.scope.is_some() {
            self.err_with_call(
                fn_id,
                decl.span,
                format!("`{}` can't be used in a shader", decl.name),
                "use a plain pure function without generics or a scope",
                call_file,
                call_span,
            );
            return None;
        }
        let Some(ret_ty) = self.sty(&func.result) else {
            self.err_with_call(
                fn_id,
                decl.span,
                format!(
                    "Shader function `{}` returns a type shaders don't support",
                    decl.name
                ),
                "return only `num`, `int`, `bool` or `Color`",
                call_file,
                call_span,
            );
            return None;
        };
        let Some(body) = &func.body else {
            self.err_with_call(
                fn_id,
                decl.span,
                format!("Built-in `{}` can't run inside a shader", decl.name),
                "use only shader math and colour functions",
                call_file,
                call_span,
            );
            return None;
        };

        let mut param_tys: Vec<(usize, STy)> = Vec::with_capacity(func.inputs.len());
        let mut sample_local: Option<usize> = None;
        for (idx, input) in func.inputs.iter().enumerate() {
            if depth == 0 && input.name == "sample" {
                let is_sample = matches!(
                    &input.ty,
                    Type::Fn(args, ret)
                        if args.len() == 2
                            && args[0] == Type::Num
                            && args[1] == Type::Num
                            && self.sty(ret) == Some(STy::Color)
                );
                if is_sample {
                    self.has_sample = true;
                    sample_local = Some(idx);
                    continue;
                }
            }
            match self.sty(&input.ty) {
                Some(ty) => param_tys.push((idx, ty)),
                None => {
                    self.err_with_call(
                        fn_id,
                        input.span,
                        format!(
                            "Input `{}` of shader function `{}` has a type shaders don't support",
                            input.name, decl.name
                        ),
                        "use only `num`, `int`, `bool` or `Color` in shaders",
                        call_file,
                        call_span,
                    );
                    return None;
                }
            }
        }

        self.visiting.push(fn_id);
        let mut fc = FnCtx {
            tr: self,
            fn_id,
            locals: &body.locals,
            depth,
            call_file,
            call_span,
            ret_ty,
            sample_local,
            next_tmp: 0,
        };

        let mut body_buf = String::new();
        let steps = fc.emit_fn_body(&body.block, &mut body_buf);
        let ok = fc.tr.errors.is_empty();
        self.visiting.pop();

        if !ok {
            return None;
        }

        let index = self.order.len();
        let mut fn_code = String::new();
        let params: Vec<String> = param_tys
            .iter()
            .map(|(i, ty)| format!("{} _v{i}", ty.agsl()))
            .collect();
        let _ = writeln!(
            fn_code,
            "{} _f{index}({}) {{",
            ret_ty.agsl(),
            params.join(", ")
        );
        fn_code.push_str(&body_buf);
        fn_code.push_str("}\n");

        self.compiled.insert(
            fn_id,
            CompiledFn {
                index,
                steps,
                agsl: fn_code,
            },
        );
        self.order.push(fn_id);
        Some(steps)
    }

    fn const_int(&self, expr: &Expr) -> Option<i64> {
        match &expr.kind {
            ExprKind::Int(n) => Some(*n),
            ExprKind::Unary(Unary::Minus, inner) => self.const_int(inner)?.checked_neg(),
            ExprKind::Binary(op, a, b) => {
                let (a, b) = (self.const_int(a)?, self.const_int(b)?);
                match op {
                    Binary::Add => a.checked_add(b),
                    Binary::Sub => a.checked_sub(b),
                    Binary::Mul => a.checked_mul(b),
                    _ => None,
                }
            }
            ExprKind::Decl(id, None) => {
                let DeclKind::Let(val) = &self.decls[*id].kind else {
                    return None;
                };
                if !val.body.block.statements.is_empty() {
                    return None;
                }
                self.const_int(val.body.block.value.as_deref()?)
            }
            _ => None,
        }
    }

    fn const_expr(&self, expr: &Expr) -> Option<(STy, String)> {
        match &expr.kind {
            ExprKind::Bool(b) => Some((STy::Bool, if *b { "true" } else { "false" }.into())),
            ExprKind::Int(n) => i32::try_from(*n).ok().map(|v| (STy::Int, fmt_i32(v))),
            ExprKind::Num(n) => fmt_f32(*n).map(|s| (STy::Num, s)),
            ExprKind::Color(c) => Some((STy::Color, fmt_color(*c))),
            ExprKind::Unary(Unary::Minus, inner) => {
                let (ty, s) = self.const_expr(inner)?;
                match ty {
                    STy::Num | STy::Int => Some((ty, format!("(-({s}))"))),
                    _ => None,
                }
            }
            ExprKind::ToNum(inner) => {
                let (_, s) = self.const_expr(inner)?;
                Some((STy::Num, format!("float({s})")))
            }
            ExprKind::Decl(id, None) => {
                let DeclKind::Let(val) = &self.decls[*id].kind else {
                    return None;
                };
                if !val.body.block.statements.is_empty() {
                    return None;
                }
                self.const_expr(val.body.block.value.as_deref()?)
            }
            _ => None,
        }
    }
}

struct FnCtx<'a, 'b> {
    tr: &'b mut Translator<'a>,
    fn_id: Id,
    locals: &'a [Local],
    depth: usize,
    call_file: usize,
    call_span: Span,
    ret_ty: STy,
    sample_local: Option<usize>,
    next_tmp: usize,
}

impl<'a> FnCtx<'a, '_> {
    fn tmp(&mut self) -> String {
        let id = self.next_tmp;
        self.next_tmp += 1;
        format!("_t{id}")
    }

    fn err(&mut self, span: Span, message: impl Into<String>, fix: &str) {
        self.tr.err_with_call(
            self.fn_id,
            span,
            message,
            fix,
            self.call_file,
            self.call_span,
        );
    }

    fn emit_fn_body(&mut self, block: &'a Block, out: &mut String) -> usize {
        let mut steps = 0usize;
        for stmt in &block.statements {
            steps = steps.saturating_add(self.emit_stmt(stmt, "  ", out));
        }
        if let Some(val) = &block.value {
            let (expr_s, s) = self.emit_expr(val, "  ", out);
            steps = steps.saturating_add(s).saturating_add(1);
            let _ = writeln!(out, "  return {expr_s};");
        } else if !ends_with_return(&block.statements) {
            let _ = writeln!(out, "  return {};", self.ret_ty.zero());
        }
        steps
    }

    fn emit_block_stmts(&mut self, block: &'a Block, indent: &str, out: &mut String) -> usize {
        let mut steps = 0usize;
        for stmt in &block.statements {
            steps = steps.saturating_add(self.emit_stmt(stmt, indent, out));
        }
        if let Some(val) = &block.value {
            let (expr_s, s) = self.emit_expr(val, indent, out);
            steps = steps.saturating_add(s);
            if !expr_s.is_empty() && val.ty != Type::Nil && val.ty != Type::Never {
                let _ = writeln!(out, "{indent}{expr_s};");
            }
        }
        steps
    }

    fn emit_stmt(&mut self, stmt: &'a Stmt, indent: &str, out: &mut String) -> usize {
        match &stmt.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                if handler.is_some() {
                    self.err(
                        stmt.span,
                        "Shaders can't handle errors or `nil`",
                        "use only numbers, bools and colours",
                    );
                    return 0;
                }
                let Some(sty) = self.tr.sty(&self.locals[*local].ty) else {
                    self.err(
                        stmt.span,
                        format!(
                            "Local `{}` has a type shaders don't support",
                            self.locals[*local].name
                        ),
                        "use only `num`, `int`, `bool` or `Color` in shaders",
                    );
                    return 0;
                };
                let (rhs, s) = self.emit_expr(value, indent, out);
                let _ = writeln!(out, "{indent}{} _v{local} = {rhs};", sty.agsl());
                s.saturating_add(1)
            }
            StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => {
                if handler.is_some() {
                    self.err(stmt.span, "Shaders can't handle errors or `nil`", "");
                    return 0;
                }
                let ExprKind::Local(local) = to.kind else {
                    self.err(
                        to.span,
                        "A shader can only assign to its own `var` locals",
                        "pass changing values in as inputs to `shader(...)`",
                    );
                    return 0;
                };
                let Some(sty) = self.tr.sty(&to.ty) else {
                    self.err(to.span, "This local has a type shaders don't support", "");
                    return 0;
                };
                let (rhs, s) = self.emit_expr(value, indent, out);
                match with {
                    None => {
                        let _ = writeln!(out, "{indent}_v{local} = {rhs};");
                    }
                    Some(op) => {
                        let lhs = format!("_v{local}");
                        let combined = self.emit_binary(*op, sty, &lhs, &rhs, stmt.span);
                        let _ = writeln!(out, "{indent}_v{local} = {combined};");
                    }
                }
                s.saturating_add(1)
            }
            StmtKind::Return(Some(val)) => {
                let (rhs, s) = self.emit_expr(val, indent, out);
                let _ = writeln!(out, "{indent}return {rhs};");
                s.saturating_add(1)
            }
            StmtKind::Return(None) => {
                let _ = writeln!(out, "{indent}return {};", self.ret_ty.zero());
                1
            }
            StmtKind::Break => {
                let _ = writeln!(out, "{indent}break;");
                1
            }
            StmtKind::Continue => {
                let _ = writeln!(out, "{indent}continue;");
                1
            }
            StmtKind::For { names, over, body } => {
                let ExprKind::Binary(Binary::Range, from, to) = &over.kind else {
                    self.err(
                        over.span,
                        "A shader loop needs a fixed count like `for i in 0..8`",
                        "replace this with a constant integer range `a..b`",
                    );
                    return 0;
                };
                let (Some(a), Some(b)) = (self.tr.const_int(from), self.tr.const_int(to)) else {
                    self.err(
                        over.span,
                        "A shader loop needs constant integer bounds like `for i in 0..8`",
                        "use fixed integers for the start and end of the range",
                    );
                    return 0;
                };
                let (Ok(a32), Ok(_b32)) = (i32::try_from(a), i32::try_from(b)) else {
                    self.err(
                        over.span,
                        "Shader loop bounds must fit in 32-bit integers",
                        "",
                    );
                    return 0;
                };
                let count = b.saturating_sub(a);
                if count <= 0 {
                    return 0;
                }
                if count > MAX_LOOP {
                    self.err(
                        over.span,
                        format!("A shader loop can run at most {MAX_LOOP} times, not {count}"),
                        "use a smaller constant range",
                    );
                    return 0;
                }
                let counter = self.tmp();
                let inner_indent = format!("{indent}  ");
                let _ = writeln!(
                    out,
                    "{indent}for (int {counter} = 0; {counter} < {count}; {counter}++) {{"
                );
                if let Some(Some(local)) = names.first() {
                    let _ = writeln!(
                        out,
                        "{inner_indent}int _v{local} = {} + {counter};",
                        fmt_i32(a32)
                    );
                }
                if let Some(Some(place)) = names.get(1) {
                    let _ = writeln!(out, "{inner_indent}int _v{place} = {counter};");
                }
                let body_steps = self.emit_block_stmts(body, &inner_indent, out);
                let _ = writeln!(out, "{indent}}}");
                (count as usize).saturating_mul(body_steps.saturating_add(1))
            }
            StmtKind::While { .. } => {
                self.err(
                    stmt.span,
                    "A shader can't use `while` loops",
                    "use a fixed-count `for i in 0..N` loop instead",
                );
                0
            }
            StmtKind::Expr { value, handler } => {
                if handler.is_some() {
                    self.err(stmt.span, "Shaders can't handle errors or `nil`", "");
                    return 0;
                }
                if let ExprKind::If {
                    branches,
                    otherwise,
                } = &value.kind
                {
                    return self.emit_if_stmt(branches, otherwise.as_ref(), indent, out);
                }
                let (expr_s, s) = self.emit_expr(value, indent, out);
                if !expr_s.is_empty() && value.ty != Type::Nil && value.ty != Type::Never {
                    let _ = writeln!(out, "{indent}{expr_s};");
                }
                s
            }
            StmtKind::State { .. }
            | StmtKind::Source { .. }
            | StmtKind::On { .. }
            | StmtKind::Look(_)
            | StmtKind::Together { .. } => {
                self.err(
                    stmt.span,
                    "This statement can't be used in a shader",
                    "use only pure math, `let`, `var`, `if` and fixed `for` loops",
                );
                0
            }
        }
    }

    fn emit_if_stmt(
        &mut self,
        branches: &'a [Branch],
        otherwise: Option<&'a Block>,
        indent: &str,
        out: &mut String,
    ) -> usize {
        let mut max_branch = 0usize;
        let mut cond_steps = 0usize;
        let inner = format!("{indent}  ");
        for (i, branch) in branches.iter().enumerate() {
            let cond_expr = match &branch.condition {
                Condition::Is(expr) => expr,
                Condition::Let(_, expr) | Condition::Case(_, expr) => {
                    self.err(
                        expr.span,
                        "Shaders can't use `if let`",
                        "use a boolean `if`",
                    );
                    return 0;
                }
            };
            if i == 0 {
                let (cond, cs) = self.emit_expr(cond_expr, indent, out);
                cond_steps = cond_steps.saturating_add(cs).saturating_add(1);
                let _ = writeln!(out, "{indent}if ({cond}) {{");
                let bs = self.emit_block_stmts(&branch.body, &inner, out);
                max_branch = max_branch.max(bs);
                let _ = writeln!(out, "{indent}}}");
            } else {
                // Flatten `else if` condition cleanly into nested `else { ... if (...) { ... } }` so
                // any helper statements needed by the condition are placed before the `if`.
                let _ = writeln!(out, "{indent}else {{");
                let rest = self.emit_if_stmt(&branches[i..], otherwise, &inner, out);
                let _ = writeln!(out, "{indent}}}");
                return cond_steps.saturating_add(max_branch.max(rest));
            }
        }
        if let Some(other) = otherwise {
            let _ = writeln!(out, "{indent}else {{");
            let es = self.emit_block_stmts(other, &inner, out);
            max_branch = max_branch.max(es);
            let _ = writeln!(out, "{indent}}}");
        }
        cond_steps.saturating_add(max_branch)
    }

    fn emit_if_expr(
        &mut self,
        branches: &'a [Branch],
        otherwise: Option<&'a Block>,
        result_ty: STy,
        indent: &str,
        out: &mut String,
    ) -> (String, usize) {
        let tmp = self.tmp();
        let _ = writeln!(
            out,
            "{indent}{} {tmp} = {};",
            result_ty.agsl(),
            result_ty.zero()
        );
        let steps = self.emit_if_assign(branches, otherwise, &tmp, indent, out);
        (tmp, steps)
    }

    fn emit_if_assign(
        &mut self,
        branches: &'a [Branch],
        otherwise: Option<&'a Block>,
        target: &str,
        indent: &str,
        out: &mut String,
    ) -> usize {
        let inner = format!("{indent}  ");
        let branch = &branches[0];
        let cond_expr = match &branch.condition {
            Condition::Is(expr) => expr,
            Condition::Let(_, expr) | Condition::Case(_, expr) => {
                self.err(
                    expr.span,
                    "Shaders can't use `if let`",
                    "use a boolean `if`",
                );
                return 0;
            }
        };
        let (cond, cs) = self.emit_expr(cond_expr, indent, out);
        let _ = writeln!(out, "{indent}if ({cond}) {{");
        let bs = self.emit_block_into(&branch.body, target, &inner, out);
        let _ = writeln!(out, "{indent}}}");
        let es = if branches.len() > 1 {
            let _ = writeln!(out, "{indent}else {{");
            let s = self.emit_if_assign(&branches[1..], otherwise, target, &inner, out);
            let _ = writeln!(out, "{indent}}}");
            s
        } else if let Some(other) = otherwise {
            let _ = writeln!(out, "{indent}else {{");
            let s = self.emit_block_into(other, target, &inner, out);
            let _ = writeln!(out, "{indent}}}");
            s
        } else {
            0
        };
        cs.saturating_add(1).saturating_add(bs.max(es))
    }

    fn emit_block_into(
        &mut self,
        block: &'a Block,
        target: &str,
        indent: &str,
        out: &mut String,
    ) -> usize {
        let mut steps = 0usize;
        for stmt in &block.statements {
            steps = steps.saturating_add(self.emit_stmt(stmt, indent, out));
        }
        if let Some(val) = &block.value {
            let (expr_s, s) = self.emit_expr(val, indent, out);
            steps = steps.saturating_add(s);
            if val.ty != Type::Never {
                let _ = writeln!(out, "{indent}{target} = {expr_s};");
            }
        }
        steps
    }

    fn emit_expr(&mut self, expr: &'a Expr, indent: &str, out: &mut String) -> (String, usize) {
        if matches!(expr.ty, Type::Private(_)) {
            self.err(
                expr.span,
                "A shader can't use a `private` value",
                "keep private data out of shaders",
            );
            return ("0.0".into(), 0);
        }
        match &expr.kind {
            ExprKind::Bool(b) => (if *b { "true" } else { "false" }.into(), 0),
            ExprKind::Int(n) => match i32::try_from(*n) {
                Ok(v) => (fmt_i32(v), 0),
                Err(_) => {
                    self.err(
                        expr.span,
                        "Shader integers must fit in 32 bits",
                        "use `num` for large values",
                    );
                    ("0".into(), 0)
                }
            },
            ExprKind::Num(n) => match fmt_f32(*n) {
                Some(s) => (s, 0),
                None => {
                    self.err(expr.span, "Shader numbers must be finite 32-bit floats", "");
                    ("0.0".into(), 0)
                }
            },
            ExprKind::Color(c) => (fmt_color(*c), 0),
            ExprKind::Local(id) => {
                if self.tr.sty(&expr.ty).is_none() {
                    self.err(
                        expr.span,
                        format!(
                            "`{}` has a type shaders don't support",
                            self.locals[*id].name
                        ),
                        "use only `num`, `int`, `bool` or `Color` in shaders",
                    );
                    return ("0.0".into(), 0);
                }
                (format!("_v{id}"), 0)
            }
            ExprKind::Decl(id, scope) => {
                if scope.is_some() {
                    self.err(
                        expr.span,
                        "A shader can't read from a scope",
                        "pass the value as an input to `shader(...)`",
                    );
                    return ("0.0".into(), 0);
                }
                let decl = &self.tr.decls[*id];
                match &decl.kind {
                    DeclKind::Let(val) => {
                        if let Some((_, s)) = val.body.block.value.as_deref().and_then(|v| {
                            if val.body.block.statements.is_empty() {
                                self.tr.const_expr(v)
                            } else {
                                None
                            }
                        }) {
                            (s, 0)
                        } else {
                            self.err(
                                expr.span,
                                format!("`{}` isn't a constant that a shader can inline", decl.name),
                                "pass it as an input to `shader(...)`, or make it a simple `let` constant",
                            );
                            ("0.0".into(), 0)
                        }
                    }
                    DeclKind::State { .. } => {
                        self.err(
                            expr.span,
                            format!("A shader can't read `state` `{}` directly", decl.name),
                            "pass it as an input to `shader(...)`",
                        );
                        ("0.0".into(), 0)
                    }
                    DeclKind::Source { .. } => {
                        self.err(
                            expr.span,
                            format!("A shader can't read `source` `{}` directly", decl.name),
                            "pass its value as an input to `shader(...)`",
                        );
                        ("0.0".into(), 0)
                    }
                    _ => {
                        self.err(
                            expr.span,
                            format!("`{}` can't be used inside a shader", decl.name),
                            "pass numbers or colours as inputs to `shader(...)`",
                        );
                        ("0.0".into(), 0)
                    }
                }
            }
            ExprKind::ToNum(inner) => {
                let (s, steps) = self.emit_expr(inner, indent, out);
                (format!("float({s})"), steps.saturating_add(1))
            }
            ExprKind::Unary(op, inner) => {
                let (s, steps) = self.emit_expr(inner, indent, out);
                let out_s = match op {
                    Unary::Minus => format!("(-({s}))"),
                    Unary::Not => format!("(!({s}))"),
                };
                (out_s, steps.saturating_add(1))
            }
            ExprKind::Binary(op @ (Binary::And | Binary::Or), left, right) => {
                let (ls, lsteps) = self.emit_expr(left, indent, out);
                let mut rbuf = String::new();
                let (rs, rsteps) = self.emit_expr(right, &format!("{indent}  "), &mut rbuf);
                if rbuf.is_empty() {
                    let sym = if *op == Binary::And { "&&" } else { "||" };
                    (
                        format!("(({ls}) {sym} ({rs}))"),
                        lsteps.saturating_add(rsteps).saturating_add(1),
                    )
                } else {
                    let tmp = self.tmp();
                    let _ = writeln!(out, "{indent}bool {tmp} = {ls};");
                    if *op == Binary::And {
                        let _ = writeln!(out, "{indent}if ({tmp}) {{");
                    } else {
                        let _ = writeln!(out, "{indent}if (!{tmp}) {{");
                    }
                    out.push_str(&rbuf);
                    let _ = writeln!(out, "{indent}  {tmp} = {rs};");
                    let _ = writeln!(out, "{indent}}}");
                    (tmp, lsteps.saturating_add(rsteps).saturating_add(1))
                }
            }
            ExprKind::Binary(op, left, right) => {
                let Some(l_ty) = self.tr.sty(&left.ty) else {
                    self.err(left.span, "This value has a type shaders don't support", "");
                    return ("0.0".into(), 0);
                };
                let (mut ls, lsteps) = self.emit_expr(left, indent, out);
                let mut r_out = String::new();
                let (rs, rsteps) = self.emit_expr(right, indent, &mut r_out);
                let steps = lsteps.saturating_add(rsteps).saturating_add(1);
                if !r_out.is_empty() {
                    let tmp = self.tmp();
                    let _ = writeln!(out, "{indent}{} {tmp} = {ls};", l_ty.agsl());
                    out.push_str(&r_out);
                    ls = tmp;
                }
                let res = self.emit_binary(*op, l_ty, &ls, &rs, expr.span);
                (res, steps)
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                let Some(sty) = self.tr.sty(&expr.ty) else {
                    self.err(
                        expr.span,
                        "This `if` gives a type shaders don't support",
                        "",
                    );
                    return ("0.0".into(), 0);
                };
                self.emit_if_expr(branches, otherwise.as_ref(), sty, indent, out)
            }
            ExprKind::Call(call) => self.emit_call(call, &expr.ty, expr.span, indent, out),
            ExprKind::ThemeValue(_, name) => {
                self.err(
                    expr.span,
                    format!("A shader function can't read theme colour `.{name}` directly"),
                    "add an `Rgb` input to the function and pass `.name` at `shader(...)`",
                );
                ("float4(0.0)".into(), 0)
            }
            _ => {
                self.err(
                    expr.span,
                    "This expression can't be used inside a shader",
                    "use only numbers, bools, colours, `if`, fixed `for` loops and pure helpers",
                );
                ("0.0".into(), 0)
            }
        }
    }

    fn emit_binary(&mut self, op: Binary, ty: STy, lhs: &str, rhs: &str, span: Span) -> String {
        match op {
            Binary::Add => format!("(({lhs}) + ({rhs}))"),
            Binary::Sub => format!("(({lhs}) - ({rhs}))"),
            Binary::Mul => format!("(({lhs}) * ({rhs}))"),
            Binary::Div => match ty {
                STy::Int => {
                    self.tr.helpers.idiv = true;
                    format!("_idiv({lhs}, {rhs})")
                }
                _ => {
                    self.tr.helpers.fdiv = true;
                    format!("_fdiv({lhs}, {rhs})")
                }
            },
            Binary::Rem => match ty {
                STy::Int => {
                    self.tr.helpers.irem = true;
                    format!("_irem({lhs}, {rhs})")
                }
                _ => {
                    self.tr.helpers.fmod = true;
                    format!("_fmod({lhs}, {rhs})")
                }
            },
            Binary::Equal => format!("(({lhs}) == ({rhs}))"),
            Binary::NotEqual => format!("(({lhs}) != ({rhs}))"),
            Binary::Less => format!("(({lhs}) < ({rhs}))"),
            Binary::LessEqual => format!("(({lhs}) <= ({rhs}))"),
            Binary::More => format!("(({lhs}) > ({rhs}))"),
            Binary::MoreEqual => format!("(({lhs}) >= ({rhs}))"),
            Binary::And => format!("(({lhs}) && ({rhs}))"),
            Binary::Or => format!("(({lhs}) || ({rhs}))"),
            Binary::Range | Binary::OrElse | Binary::Else => {
                self.err(span, "This operator can't be used inside a shader", "");
                "0.0".into()
            }
        }
    }

    fn emit_call(
        &mut self,
        call: &'a Call,
        ret_ty: &Type,
        span: Span,
        indent: &str,
        out: &mut String,
    ) -> (String, usize) {
        if call.scope.is_some() {
            self.err(span, "A shader can't call a scoped function", "");
            return ("0.0".into(), 0);
        }
        if let Target::Value(callee) = &call.to
            && let ExprKind::Local(id) = &callee.kind
            && self.sample_local == Some(*id)
        {
            if let [Some(ax), Some(ay)] = call.inputs.as_slice() {
                let (sx, stx) = self.emit_expr(ax, indent, out);
                let mut y_out = String::new();
                let (sy, sty) = self.emit_expr(ay, indent, &mut y_out);
                let sx = if y_out.is_empty() {
                    sx
                } else {
                    let tmp = self.tmp();
                    let _ = writeln!(out, "{indent}float {tmp} = {sx};");
                    out.push_str(&y_out);
                    tmp
                };
                return (
                    format!("_sample({sx}, {sy})"),
                    stx.saturating_add(sty).saturating_add(4),
                );
            }
            self.err(span, "`sample` takes `(x, y)` coordinates", "");
            return ("float4(0.0)".into(), 0);
        }
        let Target::Decl(target_id) = call.to else {
            self.err(
                span,
                "A shader can only call plain pure functions, not effects or function values",
                "call a top-level pure `fn` directly",
            );
            return ("0.0".into(), 0);
        };
        if let Some(builtin) = self.tr.builtin(target_id) {
            return self.emit_builtin(builtin, target_id, call, ret_ty, span, indent, out);
        }
        // User helper function
        let callee_steps =
            match self
                .tr
                .compile_fn(target_id, self.depth + 1, self.call_file, self.call_span)
            {
                Some(s) => s,
                None => return ("0.0".into(), 0),
            };
        let DeclKind::Fn(callee) = &self.tr.decls[target_id].kind else {
            return ("0.0".into(), 0);
        };
        let mut arg_entries: Vec<(String, STy, bool)> = Vec::with_capacity(callee.inputs.len());
        let mut total_steps = 1usize.saturating_add(callee_steps);
        for (i, input) in callee.inputs.iter().enumerate() {
            match call.inputs.get(i).and_then(Option::as_ref) {
                Some(arg_expr) => {
                    let Some(arg_sty) = self.tr.sty(&arg_expr.ty) else {
                        self.err(
                            arg_expr.span,
                            "This argument has a type shaders don't support",
                            "",
                        );
                        return ("0.0".into(), 0);
                    };
                    let mut a_out = String::new();
                    let (s, st) = self.emit_expr(arg_expr, indent, &mut a_out);
                    if !a_out.is_empty() {
                        for (prev_s, prev_ty, frozen) in &mut arg_entries {
                            if !*frozen {
                                let tmp = self.tmp();
                                let _ =
                                    writeln!(out, "{indent}{} {tmp} = {prev_s};", prev_ty.agsl());
                                *prev_s = tmp;
                                *frozen = true;
                            }
                        }
                        out.push_str(&a_out);
                    }
                    arg_entries.push((s, arg_sty, false));
                    total_steps = total_steps.saturating_add(st);
                }
                None => {
                    if let Some(def) = input.default.get()
                        && def.block.statements.is_empty()
                        && let Some(v) = &def.block.value
                        && let Some((sty, s)) = self.tr.const_expr(v)
                    {
                        arg_entries.push((s, sty, true));
                    } else {
                        self.err(
                            span,
                            format!(
                                "Pass `{}` explicitly when calling `{}` from a shader",
                                input.name, self.tr.decls[target_id].name
                            ),
                            "",
                        );
                        return ("0.0".into(), 0);
                    }
                }
            }
        }
        let arg_strs: Vec<String> = arg_entries.into_iter().map(|(s, _, _)| s).collect();
        let fn_idx = self.tr.compiled[&target_id].index;
        (format!("_f{fn_idx}({})", arg_strs.join(", ")), total_steps)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_builtin(
        &mut self,
        builtin: Builtin,
        target_id: Id,
        call: &'a Call,
        ret_ty: &Type,
        span: Span,
        indent: &str,
        out: &mut String,
    ) -> (String, usize) {
        // `min`/`max` also have list overloads in language.drip; ensure numeric types here.
        if self.tr.sty(ret_ty).is_none() {
            self.err(span, "This call gives a type shaders don't support", "");
            return ("0.0".into(), 0);
        }
        let DeclKind::Fn(func) = &self.tr.decls[target_id].kind else {
            return ("0.0".into(), 0);
        };
        let mut arg_entries: Vec<(String, STy, bool)> = Vec::with_capacity(func.inputs.len());
        let mut steps = builtin.steps();
        for (i, input) in func.inputs.iter().enumerate() {
            match call.inputs.get(i).and_then(Option::as_ref) {
                Some(arg_expr) => {
                    let Some(arg_sty) = self.tr.sty(&arg_expr.ty) else {
                        self.err(
                            arg_expr.span,
                            "This argument has a type shaders don't support",
                            "",
                        );
                        return ("0.0".into(), 0);
                    };
                    let mut a_out = String::new();
                    let (s, st) = self.emit_expr(arg_expr, indent, &mut a_out);
                    if !a_out.is_empty() {
                        for (prev_s, prev_ty, frozen) in &mut arg_entries {
                            if !*frozen {
                                let tmp = self.tmp();
                                let _ =
                                    writeln!(out, "{indent}{} {tmp} = {prev_s};", prev_ty.agsl());
                                *prev_s = tmp;
                                *frozen = true;
                            }
                        }
                        out.push_str(&a_out);
                    }
                    arg_entries.push((s, arg_sty, false));
                    steps = steps.saturating_add(st);
                }
                None => {
                    if let Some(def) = input.default.get()
                        && def.block.statements.is_empty()
                        && let Some(v) = &def.block.value
                        && let Some((sty, s)) = self.tr.const_expr(v)
                    {
                        arg_entries.push((s, sty, true));
                    } else {
                        self.err(span, "Missing argument in shader helper call", "");
                        return ("0.0".into(), 0);
                    }
                }
            }
        }
        let args: Vec<String> = arg_entries.into_iter().map(|(s, _, _)| s).collect();
        let expr_s = match builtin {
            Builtin::Min => {
                if *ret_ty == Type::Int {
                    self.tr.helpers.imin = true;
                    format!("_imin({}, {})", args[0], args[1])
                } else {
                    format!("min({}, {})", args[0], args[1])
                }
            }
            Builtin::Max => {
                if *ret_ty == Type::Int {
                    self.tr.helpers.imax = true;
                    format!("_imax({}, {})", args[0], args[1])
                } else {
                    format!("max({}, {})", args[0], args[1])
                }
            }
            Builtin::Abs => {
                if *ret_ty == Type::Int {
                    self.tr.helpers.iabs = true;
                    format!("_iabs({})", args[0])
                } else {
                    format!("abs({})", args[0])
                }
            }
            Builtin::Floor => {
                self.tr.helpers.toint = true;
                format!("_toint({})", args[0])
            }
            Builtin::Ceil => {
                self.tr.helpers.ceil = true;
                format!("_ceil({})", args[0])
            }
            Builtin::Round => {
                self.tr.helpers.round = true;
                format!("_round({})", args[0])
            }
            Builtin::Div => {
                self.tr.helpers.idiv = true;
                format!("_idiv({}, {})", args[0], args[1])
            }
            Builtin::Sin => {
                self.tr.helpers.sin = true;
                format!("_sin({})", args[0])
            }
            Builtin::Cos => {
                self.tr.helpers.cos = true;
                format!("_cos({})", args[0])
            }
            Builtin::Sqrt => {
                self.tr.helpers.sqrt = true;
                format!("_sqrt({})", args[0])
            }
            Builtin::Ln => {
                self.tr.helpers.ln = true;
                format!("_ln({})", args[0])
            }
            Builtin::Clamp => {
                self.tr.helpers.clamp = true;
                format!("_clamp({}, {}, {})", args[0], args[1], args[2])
            }
            Builtin::Mix => format!("mix({}, {}, {})", args[0], args[1], args[2]),
            Builtin::Smoothstep => {
                self.tr.helpers.smooth = true;
                format!("_smooth({}, {}, {})", args[0], args[1], args[2])
            }
            Builtin::Fract => format!("fract({})", args[0]),
            Builtin::Atan2 => {
                self.tr.helpers.atan2 = true;
                format!("_atan2({}, {})", args[0], args[1])
            }
            Builtin::Rgba => {
                self.tr.helpers.rgba = true;
                format!("_rgba({}, {}, {}, {})", args[0], args[1], args[2], args[3])
            }
            Builtin::Rgb => {
                self.tr.helpers.rgba = true;
                format!("_rgba({}, {}, {}, 1.0)", args[0], args[1], args[2])
            }
            Builtin::Red => format!("({}).r", args[0]),
            Builtin::Green => format!("({}).g", args[0]),
            Builtin::Blue => format!("({}).b", args[0]),
            Builtin::Alpha => format!("({}).a", args[0]),
            Builtin::WithAlpha => {
                self.tr.helpers.walpha = true;
                format!("_walpha({}, {})", args[0], args[1])
            }
            Builtin::Blend => {
                self.tr.helpers.blend = true;
                format!("_blend({}, {}, {})", args[0], args[1], args[2])
            }
        };
        (expr_s, steps)
    }
}

fn ends_with_return(stmts: &[Stmt]) -> bool {
    matches!(stmts.last().map(|s| &s.kind), Some(StmtKind::Return(_)))
}

fn fmt_i32(v: i32) -> String {
    if v == i32::MIN {
        "(-2147483647 - 1)".into()
    } else if v < 0 {
        format!("({v})")
    } else {
        v.to_string()
    }
}

fn fmt_f32(n: f64) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    let f = n as f32;
    if !f.is_finite() {
        return None;
    }
    let f = if f == 0.0 { 0.0f32 } else { f };
    let mut s = format!("{f:?}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        s.push_str(".0");
    }
    if f < 0.0 {
        Some(format!("({s})"))
    } else {
        Some(s)
    }
}

fn fmt_color(rgb: u32) -> String {
    let r = f64::from((rgb >> 16) & 0xff) / 255.0;
    let g = f64::from((rgb >> 8) & 0xff) / 255.0;
    let b = f64::from(rgb & 0xff) / 255.0;
    format!(
        "float4({}, {}, {}, 1.0)",
        fmt_f32(r).unwrap_or_else(|| "0.0".into()),
        fmt_f32(g).unwrap_or_else(|| "0.0".into()),
        fmt_f32(b).unwrap_or_else(|| "0.0".into()),
    )
}
