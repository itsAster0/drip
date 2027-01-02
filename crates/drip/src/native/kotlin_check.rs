//! Checks that the Kotlin class of an answer overrides the interface that `drip native` writes for its effect.

use super::kotlin::Method;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Something that the Kotlin class has to change.
pub struct Problem {
    pub message: String,
    pub fix: String,
}

#[derive(Clone, Debug)]
struct KtClass {
    name: String,
    path: PathBuf,
    supers: Vec<String>,
    methods: Vec<KtMethod>,
}

#[derive(Clone, Debug)]
struct KtMethod {
    name: String,
    params: Vec<KtParam>,
    is_override: bool,
}

#[derive(Clone, Debug)]
struct KtParam {
    name: String,
    /// Canonical type text: package names removed, no spaces.
    ty: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str,
    Number,
    Punct(String),
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: usize,
}

/// All mismatches between the generated methods of `effect` and the class `class_name` in a plugin's Kotlin files.
pub fn check(
    methods: &[Method],
    kotlin: &[(PathBuf, String)],
    class_name: &str,
    effect: &str,
) -> Vec<Problem> {
    let mut classes: BTreeMap<String, KtClass> = BTreeMap::new();
    for (path, text) in kotlin {
        for class in parse_file(path, text) {
            classes.entry(class.name.clone()).or_insert(class);
        }
    }
    let Some(answer) = classes.get(class_name) else {
        return vec![];
    };
    let all = all_methods(&classes, class_name);
    let path = answer.path.display().to_string();
    let mut problems = vec![];
    for expected in methods {
        let want: Vec<(String, String)> = expected
            .params
            .iter()
            .map(|(name, ty)| (name.clone(), canonical_type(&tokenize(ty))))
            .collect();
        let want_sig = signature(&expected.name, &want);
        let candidates: Vec<&KtMethod> = all
            .iter()
            .filter(|method| method.name == expected.name)
            .collect();
        let matches = |method: &&KtMethod| {
            method.is_override
                && method.params.len() == want.len()
                && method
                    .params
                    .iter()
                    .zip(&want)
                    .all(|(found, (_, ty))| found.ty == *ty)
        };
        if candidates.iter().any(matches) {
            continue;
        }
        if !expected.required {
            // `words` and `listening` have bodies in the interface, so a class may leave them out.
            if let Some(found) = candidates.iter().find(|method| method.is_override) {
                let target = format!(
                    "{effect}.{}",
                    expected.drip.as_deref().unwrap_or(&expected.name)
                );
                problems.push(mismatch(
                    class_name,
                    &path,
                    &target,
                    &want_sig,
                    want.len(),
                    found,
                ));
            }
            continue;
        }
        if let Some(found) = candidates.iter().find(|method| method.is_override) {
            let target = format!(
                "{effect}.{}",
                expected.drip.as_deref().unwrap_or(&expected.name)
            );
            problems.push(mismatch(
                class_name,
                &path,
                &target,
                &want_sig,
                want.len(),
                found,
            ));
            continue;
        }
        if let Some(found) = candidates.first() {
            let found_sig = found_signature(found);
            problems.push(Problem {
                message: format!(
                    "The Kotlin class `{class_name}` in `{path}` has `{found_sig}` for `{effect}.{}`, but it needs `override`: `{want_sig}`",
                    expected.drip.as_deref().unwrap_or(&expected.name)
                ),
                fix: format!("change it in `{class_name}` to `{want_sig}`"),
            });
            continue;
        }
        if let Some(original) = expected.drip.as_deref()
            && original != expected.name
            && let Some(found) = all.iter().find(|method| method.name == original)
        {
            let found_sig = found_signature(found);
            problems.push(Problem {
                message: format!(
                    "The Kotlin class `{class_name}` in `{path}` has `{found_sig}` for `{effect}.{original}`, but Kotlin renames `{original}` to `{}`; the interface needs `{want_sig}`",
                    expected.name
                ),
                fix: format!(
                    "rename `{}` in `{class_name}` to `{}`",
                    found.name, want_sig
                ),
            });
            continue;
        }
        problems.push(Problem {
            message: format!(
                "The Kotlin class `{class_name}` in `{path}` doesn't override `{want_sig}` for `{effect}.{}`",
                expected.drip.as_deref().unwrap_or(&expected.name)
            ),
            fix: format!("add `{want_sig}` to `{class_name}`"),
        });
    }
    problems
}

fn mismatch(
    class_name: &str,
    path: &str,
    target: &str,
    want_sig: &str,
    want_len: usize,
    found: &KtMethod,
) -> Problem {
    let found_sig = found_signature(found);
    let why = if found.params.len() != want_len {
        "the wrong number of parameters"
    } else {
        "different parameter types"
    };
    Problem {
        message: format!(
            "The Kotlin class `{class_name}` in `{path}` overrides `{target}` with {why}: `{found_sig}`; the interface needs `{want_sig}`"
        ),
        fix: format!("change `{}` in `{class_name}` to `{want_sig}`", found.name),
    }
}

fn signature(name: &str, params: &[(String, String)]) -> String {
    let all: Vec<String> = params
        .iter()
        .map(|(name, ty)| format!("{name}: {}", show_type(ty)))
        .collect();
    format!("override fun {name}({})", all.join(", "))
}

fn found_signature(method: &KtMethod) -> String {
    let all: Vec<String> = method
        .params
        .iter()
        .map(|param| format!("{}: {}", param.name, show_type(&param.ty)))
        .collect();
    format!(
        "{}fun {}({})",
        if method.is_override { "override " } else { "" },
        method.name,
        all.join(", ")
    )
}

fn show_type(canonical: &str) -> String {
    canonical.replace(',', ", ").replace("->", " -> ")
}

/// The methods of the class and of the base classes of the same plugin.
fn all_methods(classes: &BTreeMap<String, KtClass>, name: &str) -> Vec<KtMethod> {
    let mut seen = HashSet::new();
    let mut all = vec![];
    collect_methods(classes, name, &mut seen, &mut all);
    all
}

fn collect_methods(
    classes: &BTreeMap<String, KtClass>,
    name: &str,
    seen: &mut HashSet<String>,
    all: &mut Vec<KtMethod>,
) {
    if !seen.insert(name.to_string()) {
        return;
    }
    let Some(class) = classes.get(name) else {
        return;
    };
    all.extend(class.methods.iter().cloned());
    for parent in &class.supers {
        collect_methods(classes, parent, seen, all);
    }
}

fn parse_file(path: &Path, text: &str) -> Vec<KtClass> {
    let tokens = tokenize(text);
    let mut classes = vec![];
    let mut i = 0;
    while i < tokens.len() {
        let is_class = matches!(&tokens[i].tok, Tok::Ident(name) if name == "class");
        if is_class
            && i + 1 < tokens.len()
            && let Tok::Ident(name) = &tokens[i + 1].tok
        {
            let class_literal = i > 0 && matches!(&tokens[i - 1].tok, Tok::Punct(p) if p == "::");
            if !class_literal {
                let (class, next) = parse_class(&tokens, i, name.clone(), path);
                classes.push(class);
                i = next;
                continue;
            }
        }
        i += 1;
    }
    classes
}

fn parse_class(tokens: &[Token], class_idx: usize, name: String, path: &Path) -> (KtClass, usize) {
    let mut i = class_idx + 2;
    let (mut paren, mut angle, mut bracket) = (0i32, 0i32, 0i32);
    let mut in_supers = false;
    let mut supers: Vec<Vec<Token>> = vec![];
    let mut current = vec![];
    let mut body = None;
    let mut prev_line = tokens[class_idx + 1].line;
    while i < tokens.len() {
        let token = &tokens[i];
        if token.line > prev_line && paren == 0 && angle == 0 && bracket == 0 {
            let starts = matches!(&token.tok, Tok::Punct(p) if p == "{" || p == ":" || p == ",");
            let continues = i > 0
                && matches!(&tokens[i - 1].tok, Tok::Punct(p) if p == ":" || p == "," || p == ".");
            if !starts && !continues {
                break;
            }
        }
        match &token.tok {
            Tok::Punct(p) if p == "(" => paren += 1,
            Tok::Punct(p) if p == ")" => paren = (paren - 1).max(0),
            Tok::Punct(p) if p == "[" => bracket += 1,
            Tok::Punct(p) if p == "]" => bracket = (bracket - 1).max(0),
            Tok::Punct(p) if p == "<" && paren == 0 && bracket == 0 => angle += 1,
            Tok::Punct(p) if p == ">" && paren == 0 && bracket == 0 && angle > 0 => angle -= 1,
            Tok::Punct(p) if p == "{" && paren == 0 && angle == 0 && bracket == 0 => {
                body = Some(i);
                break;
            }
            Tok::Punct(p) if p == ":" && paren == 0 && angle == 0 && bracket == 0 => {
                in_supers = true;
            }
            Tok::Ident(s)
                if in_supers && paren == 0 && angle == 0 && bracket == 0 && s == "where" =>
            {
                if !current.is_empty() {
                    supers.push(std::mem::take(&mut current));
                }
                break;
            }
            Tok::Punct(p) if p == "," && in_supers && paren == 0 && angle == 0 && bracket == 0 => {
                if !current.is_empty() {
                    supers.push(std::mem::take(&mut current));
                }
            }
            _ => {
                if in_supers && paren == 0 && angle == 0 && bracket == 0 {
                    current.push(token.clone());
                }
            }
        }
        prev_line = token.line;
        i += 1;
    }
    if in_supers && !current.is_empty() {
        supers.push(current);
    }
    let supers = supers.iter().filter_map(|part| super_name(part)).collect();
    let (methods, next) = match body {
        Some(open) => {
            let close = matching_brace(tokens, open);
            let inner = &tokens[(open + 1).min(tokens.len())..close.min(tokens.len())];
            (parse_methods(inner), (close + 1).min(tokens.len()))
        }
        None => (vec![], i),
    };
    (
        KtClass {
            name,
            path: path.to_path_buf(),
            supers,
            methods,
        },
        next,
    )
}

fn super_name(tokens: &[Token]) -> Option<String> {
    let mut i = 0;
    let mut last = None;
    while i < tokens.len() {
        match &tokens[i].tok {
            Tok::Punct(p) if p == "@" => {
                i += 1;
                while i < tokens.len() {
                    if matches!(&tokens[i].tok, Tok::Ident(_)) {
                        i += 1;
                        if i + 1 < tokens.len()
                            && matches!(&tokens[i].tok, Tok::Punct(p) if p == ".")
                            && matches!(&tokens[i + 1].tok, Tok::Ident(_))
                        {
                            i += 1;
                            continue;
                        }
                    }
                    break;
                }
                if i < tokens.len() && matches!(&tokens[i].tok, Tok::Punct(p) if p == "(") {
                    i = matching_paren(tokens, i).map_or(tokens.len(), |it| it + 1);
                }
            }
            Tok::Ident(name) if name == "by" => break,
            Tok::Ident(name) => {
                last = Some(name.clone());
                i += 1;
            }
            Tok::Punct(p) if p == "<" || p == "(" => break,
            _ => i += 1,
        }
    }
    last
}

fn matching_brace(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0i32;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match &token.tok {
            Tok::Punct(p) if p == "{" => depth += 1,
            Tok::Punct(p) if p == "}" => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn matching_paren(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match &token.tok {
            Tok::Punct(p) if p == "(" => depth += 1,
            Tok::Punct(p) if p == ")" => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_methods(tokens: &[Token]) -> Vec<KtMethod> {
    let mut methods = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i].tok {
            Tok::Punct(p) if p == "{" => depth += 1,
            Tok::Punct(p) if p == "}" => depth = (depth - 1).max(0),
            Tok::Ident(name) if name == "fun" && depth == 0 => {
                if let Some((method, next)) = parse_method(tokens, i) {
                    methods.push(method);
                    i = next;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    methods
}

fn parse_method(tokens: &[Token], fun: usize) -> Option<(KtMethod, usize)> {
    let is_override = has_override(tokens, fun);
    let mut i = fun + 1;
    let mut angle = 0i32;
    while i < tokens.len() {
        match &tokens[i].tok {
            Tok::Punct(p) if p == "<" => angle += 1,
            Tok::Punct(p) if p == ">" && angle > 0 => angle -= 1,
            Tok::Punct(p) if p == "(" && angle == 0 => break,
            Tok::Punct(p) if p == "{" || p == "=" || p == ";" => return None,
            _ => {}
        }
        i += 1;
    }
    if i >= tokens.len() {
        return None;
    }
    let open = i;
    let mut name = None;
    let mut j = open;
    while j > fun + 1 {
        j -= 1;
        if let Tok::Ident(word) = &tokens[j].tok {
            name = Some(word.clone());
            break;
        }
        if matches!(&tokens[j].tok, Tok::Punct(p) if p == ")" || p == "]" || p == ">") {
            continue;
        }
    }
    let name = name?;
    let close = matching_paren(tokens, open)?;
    let params = parse_params(&tokens[open + 1..close]);
    Some((
        KtMethod {
            name,
            params,
            is_override,
        },
        close + 1,
    ))
}

const MODIFIERS: [&str; 20] = [
    "public",
    "private",
    "protected",
    "internal",
    "open",
    "final",
    "abstract",
    "suspend",
    "tailrec",
    "operator",
    "infix",
    "inline",
    "noinline",
    "crossinline",
    "external",
    "expect",
    "actual",
    "const",
    "lateinit",
    "vararg",
];

fn has_override(tokens: &[Token], fun: usize) -> bool {
    let mut i = fun;
    while i > 0 {
        i -= 1;
        match &tokens[i].tok {
            Tok::Ident(name) if name == "override" => return true,
            Tok::Ident(name) if MODIFIERS.contains(&name.as_str()) => {}
            Tok::Punct(p) if p == ")" => {
                let Some(open) = find_open_paren(tokens, i) else {
                    return false;
                };
                if open == 0 {
                    return false;
                }
                let mut at = open - 1;
                if !matches!(&tokens[at].tok, Tok::Ident(_)) {
                    return false;
                }
                while at >= 2
                    && matches!(&tokens[at - 1].tok, Tok::Punct(p) if p == ".")
                    && matches!(&tokens[at - 2].tok, Tok::Ident(_))
                {
                    at -= 2;
                }
                if at > 0 && matches!(&tokens[at - 1].tok, Tok::Punct(p) if p == "@") {
                    i = at - 1;
                } else {
                    return false;
                }
            }
            Tok::Ident(_) if i > 0 && matches!(&tokens[i - 1].tok, Tok::Punct(p) if p == "@") => {
                i -= 1;
            }
            Tok::Ident(_) => return false,
            _ => return false,
        }
    }
    false
}

fn find_open_paren(tokens: &[Token], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = close;
    loop {
        match &tokens[i].tok {
            Tok::Punct(p) if p == ")" => depth += 1,
            Tok::Punct(p) if p == "(" => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

fn parse_params(tokens: &[Token]) -> Vec<KtParam> {
    let mut groups: Vec<Vec<Token>> = vec![];
    let mut current = vec![];
    let (mut paren, mut bracket, mut brace, mut angle) = (0i32, 0i32, 0i32, 0i32);
    let mut in_default = false;
    for token in tokens {
        match &token.tok {
            Tok::Punct(p) if p == "(" => {
                paren += 1;
                current.push(token.clone());
            }
            Tok::Punct(p) if p == ")" => {
                paren = (paren - 1).max(0);
                current.push(token.clone());
            }
            Tok::Punct(p) if p == "[" => {
                bracket += 1;
                current.push(token.clone());
            }
            Tok::Punct(p) if p == "]" => {
                bracket = (bracket - 1).max(0);
                current.push(token.clone());
            }
            Tok::Punct(p) if p == "{" => {
                brace += 1;
                current.push(token.clone());
            }
            Tok::Punct(p) if p == "}" => {
                brace = (brace - 1).max(0);
                current.push(token.clone());
            }
            Tok::Punct(p)
                if p == "<" && !in_default && paren == 0 && bracket == 0 && brace == 0 =>
            {
                angle += 1;
                current.push(token.clone());
            }
            Tok::Punct(p)
                if p == ">"
                    && !in_default
                    && paren == 0
                    && bracket == 0
                    && brace == 0
                    && angle > 0 =>
            {
                angle -= 1;
                current.push(token.clone());
            }
            Tok::Punct(p)
                if p == ","
                    && !in_default
                    && paren == 0
                    && bracket == 0
                    && brace == 0
                    && angle == 0 =>
            {
                if !current.is_empty() {
                    groups.push(std::mem::take(&mut current));
                }
                in_default = false;
            }
            Tok::Punct(p)
                if p == "="
                    && !in_default
                    && paren == 0
                    && bracket == 0
                    && brace == 0
                    && angle == 0 =>
            {
                in_default = true;
                current.push(token.clone());
            }
            _ => current.push(token.clone()),
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
        .into_iter()
        .filter_map(|group| parse_param(&group))
        .collect()
}

const PARAM_MODIFIERS: [&str; 8] = [
    "vararg",
    "noinline",
    "crossinline",
    "val",
    "var",
    "private",
    "public",
    "protected",
];

fn parse_param(tokens: &[Token]) -> Option<KtParam> {
    let mut i = 0;
    loop {
        if i >= tokens.len() {
            return None;
        }
        match &tokens[i].tok {
            Tok::Punct(p) if p == "@" => {
                i += 1;
                while i < tokens.len() {
                    if matches!(&tokens[i].tok, Tok::Ident(_)) {
                        i += 1;
                        if i + 1 < tokens.len()
                            && matches!(&tokens[i].tok, Tok::Punct(p) if p == ".")
                            && matches!(&tokens[i + 1].tok, Tok::Ident(_))
                        {
                            i += 1;
                            continue;
                        }
                    }
                    break;
                }
                if i < tokens.len() && matches!(&tokens[i].tok, Tok::Punct(p) if p == "(") {
                    i = matching_paren(tokens, i).map_or(tokens.len(), |it| it + 1);
                }
            }
            Tok::Ident(name) if PARAM_MODIFIERS.contains(&name.as_str()) => i += 1,
            _ => break,
        }
    }
    if i >= tokens.len() {
        return None;
    }
    let mut depth = 0i32;
    let mut colon = None;
    for (at, token) in tokens.iter().enumerate().skip(i) {
        match &token.tok {
            Tok::Punct(p) if p == "(" || p == "[" || p == "<" => depth += 1,
            Tok::Punct(p) if p == ")" || p == "]" || p == ">" => depth = (depth - 1).max(0),
            Tok::Punct(p) if p == ":" && depth == 0 => {
                colon = Some(at);
                break;
            }
            _ => {}
        }
    }
    let Some(colon) = colon else {
        let name = tokens[i..]
            .iter()
            .find_map(|token| match &token.tok {
                Tok::Ident(name) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "_".into());
        return Some(KtParam {
            name,
            ty: String::new(),
        });
    };
    let name = tokens[i..colon]
        .iter()
        .rev()
        .find_map(|token| match &token.tok {
            Tok::Ident(name) => Some(name.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "_".into());
    let mut ty = vec![];
    let mut depth = 0i32;
    for token in &tokens[colon + 1..] {
        match &token.tok {
            Tok::Punct(p) if p == "(" || p == "[" || p == "<" => {
                depth += 1;
                ty.push(token.clone());
            }
            Tok::Punct(p) if p == ")" || p == "]" || p == ">" => {
                depth = (depth - 1).max(0);
                ty.push(token.clone());
            }
            Tok::Punct(p) if p == "=" && depth == 0 => break,
            _ => ty.push(token.clone()),
        }
    }
    Some(KtParam {
        name,
        ty: canonical_type(&ty),
    })
}

/// A type without package names or spaces, for comparison.
fn canonical_type(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i].tok {
            Tok::Ident(name) => {
                let mut last = name.clone();
                while i + 2 < tokens.len()
                    && matches!(&tokens[i + 1].tok, Tok::Punct(p) if p == ".")
                    && matches!(&tokens[i + 2].tok, Tok::Ident(_))
                {
                    if let Tok::Ident(next) = &tokens[i + 2].tok {
                        last = next.clone();
                    }
                    i += 2;
                }
                out += &last;
            }
            Tok::Punct(p) => out += p,
            Tok::Str | Tok::Number => {}
        }
        i += 1;
    }
    out
}

fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut line = 1usize;
    let mut all = vec![];
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let mut depth = 1;
            i += 2;
            while i < chars.len() && depth > 0 {
                if chars[i] == '\n' {
                    line += 1;
                    i += 1;
                } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if c == '"' {
            if chars.get(i + 1) == Some(&'"') && chars.get(i + 2) == Some(&'"') {
                i += 3;
                while i < chars.len() {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    if chars[i] == '"'
                        && chars.get(i + 1) == Some(&'"')
                        && chars.get(i + 2) == Some(&'"')
                    {
                        i += 3;
                        break;
                    }
                    i += 1;
                }
            } else {
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    if d == '\\' {
                        i += 2;
                        continue;
                    }
                    if d == '\n' {
                        line += 1;
                    }
                    if d == '"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            all.push(Token {
                tok: Tok::Str,
                line,
            });
            continue;
        }
        if c == '\'' {
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                if d == '\\' {
                    i += 2;
                    continue;
                }
                if d == '\n' {
                    line += 1;
                }
                if d == '\'' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            all.push(Token {
                tok: Tok::Str,
                line,
            });
            continue;
        }
        if c == '`' {
            i += 1;
            let mut name = String::new();
            while i < chars.len() && chars[i] != '`' && chars[i] != '\n' {
                name.push(chars[i]);
                i += 1;
            }
            if chars.get(i) == Some(&'`') {
                i += 1;
            }
            all.push(Token {
                tok: Tok::Ident(name),
                line,
            });
            continue;
        }
        if c.is_alphabetic() || c == '_' || c == '$' {
            let mut name = String::new();
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                name.push(chars[i]);
                i += 1;
            }
            all.push(Token {
                tok: Tok::Ident(name),
                line,
            });
            continue;
        }
        if c.is_ascii_digit() {
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            all.push(Token {
                tok: Tok::Number,
                line,
            });
            continue;
        }
        if c == '-' && chars.get(i + 1) == Some(&'>') {
            all.push(Token {
                tok: Tok::Punct("->".into()),
                line,
            });
            i += 2;
            continue;
        }
        if c == ':' && chars.get(i + 1) == Some(&':') {
            all.push(Token {
                tok: Tok::Punct("::".into()),
                line,
            });
            i += 2;
            continue;
        }
        all.push(Token {
            tok: Tok::Punct(c.to_string()),
            line,
        });
        i += 1;
    }
    all
}
