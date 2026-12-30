//! Reads what `javap -v` says about classes, and since when Android has them.

use super::OLDEST;

#[derive(Clone, Debug, Default)]
pub struct Class {
    /// `android.webkit.WebMessagePort$WebMessageCallback`
    pub name: String,
    pub is_interface: bool,
    pub is_final: bool,
    pub is_abstract: bool,
    /// Whether it's only there inside of an object of another class, or for what extends that class. An app can't make such a one by itself.
    pub is_inner: bool,
    /// What it extends and implements, the class first.
    pub above: Vec<String>,
    /// The names in its `<..>`.
    pub params: Vec<String>,
    pub constants: Vec<Constant>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
}

#[derive(Clone, Debug)]
pub struct Constant {
    pub name: String,
    /// As it's written in Drip.
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub is_static: bool,
    pub is_final: bool,
    pub since: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Method {
    /// `new` for a constructor.
    pub name: String,
    pub inputs: Vec<Input>,
    pub result: Ty,
    /// Android says that it always gives something.
    pub is_sure: bool,
    /// The types as Java writes them, with `<..>`, for Kotlin: the inputs and the result.
    pub written: (Vec<String>, String),
    pub is_static: bool,
    pub is_abstract: bool,
    pub is_final: bool,
    pub is_protected: bool,
    /// Whether it has a `<..>` of its own.
    pub is_generic: bool,
    pub since: Option<u32>,
    descriptor: String,
}

#[derive(Clone, Debug)]
pub struct Input {
    pub name: String,
    pub ty: Ty,
    pub is_nullable: bool,
    pub is_sure: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    Void,
    Bool,
    /// `int`, `long`, `short`, `byte` or `char`
    Whole(&'static str),
    /// `float` or `double`
    Part(&'static str),
    /// `java.lang.String` and `java.lang.CharSequence`
    Text,
    Sequence,
    Array(Box<Ty>),
    Class(String),
}

impl Ty {
    /// As the bridge finds it.
    pub fn java(&self) -> String {
        match self {
            Ty::Void => "void".into(),
            Ty::Bool => "boolean".into(),
            Ty::Whole(name) | Ty::Part(name) => (*name).into(),
            Ty::Text => "java.lang.String".into(),
            Ty::Sequence => "java.lang.CharSequence".into(),
            Ty::Array(of) => of.java() + "[]",
            Ty::Class(name) => name.clone(),
        }
    }

    /// For a comment.
    pub fn shown(&self) -> String {
        match self {
            Ty::Bool => "a `bool`".into(),
            Ty::Whole(_) => "an `int`".into(),
            Ty::Part(_) => "a `num`".into(),
            Ty::Text | Ty::Sequence => "a `text`".into(),
            Ty::Void => "nothing".into(),
            _ => format!("a `{}`", self.java()),
        }
    }

    /// From a descriptor such as `(ILjava/lang/String;)V`.
    fn read(text: &str) -> Option<(Ty, &str)> {
        let rest = &text[1..];
        Some(match text.as_bytes().first()? {
            b'V' => (Ty::Void, rest),
            b'Z' => (Ty::Bool, rest),
            b'I' => (Ty::Whole("int"), rest),
            b'J' => (Ty::Whole("long"), rest),
            b'S' => (Ty::Whole("short"), rest),
            b'B' => (Ty::Whole("byte"), rest),
            b'C' => (Ty::Whole("char"), rest),
            b'F' => (Ty::Part("float"), rest),
            b'D' => (Ty::Part("double"), rest),
            b'[' => {
                let (of, rest) = Ty::read(rest)?;
                (Ty::Array(of.into()), rest)
            }
            b'L' => {
                let (name, rest) = rest.split_once(';')?;
                let ty = match name {
                    "java/lang/String" => Ty::Text,
                    "java/lang/CharSequence" => Ty::Sequence,
                    name => Ty::Class(name.replace('/', ".")),
                };
                (ty, rest)
            }
            _ => return None,
        })
    }
}

impl Method {
    /// `(ILjava/lang/String;` of `(ILjava/lang/String;)V`
    fn inputs_only(&self) -> &str {
        self.descriptor.split(')').next().unwrap_or("")
    }

    /// Whether one of these stands in its types.
    fn names_any(&self, params: &[String]) -> bool {
        let types = self.written.0.iter().chain([&self.written.1]);
        let mut words =
            types.flat_map(|it| it.split(|it: char| !it.is_alphanumeric() && it != '.'));
        words.any(|it| params.iter().any(|name| name == it.trim_matches('.')))
    }

    pub fn is_made(&self) -> bool {
        self.name == "new"
    }

    /// Whether this constructor needs nothing from a script: it takes nothing, or only the thread that Android calls on.
    pub fn is_usual(&self) -> bool {
        self.inputs.is_empty() || self.key() == "new(android.os.Handler)"
    }

    /// `loadUrl(java.lang.String)`
    pub fn key(&self) -> String {
        let types: Vec<String> = self.inputs.iter().map(|it| it.ty.java()).collect();
        format!("{}({})", self.name, types.join(","))
    }
}

impl Class {
    /// Whether a script can fill it in: an interface, or a class that the name says is made for that.
    pub fn can_extend(&self) -> bool {
        const MADE_FOR: [&str; 7] = [
            "Client",
            "Callback",
            "Callback2",
            "Listener",
            "Observer",
            "Receiver",
            "Adapter",
        ];
        self.is_interface
            || self.makers().any(|it| it.is_usual())
                && MADE_FOR.iter().any(|it| self.name.ends_with(it))
    }

    /// The constructors that a class which extends this one can call.
    pub fn makers(&self) -> impl Iterator<Item = &Method> {
        let all = self.methods.iter();
        all.filter(|it| {
            let open = !self.is_final && !self.is_interface && !self.is_inner;
            it.is_made() && !it.is_generic && open
        })
    }

    /// The classes in its functions.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let methods = self.methods.iter();
        let methods = methods.flat_map(|it| it.inputs.iter().map(|it| &it.ty).chain([&it.result]));
        let all = methods.chain(self.fields.iter().map(|it| &it.ty));
        all.filter_map(|it| match it {
            Ty::Class(name) => Some(&**name),
            _ => None,
        })
    }
}

/// Each class of an output of `javap -v -protected`.
pub fn classes(text: &str) -> Vec<Class> {
    let mut all = vec![];
    let mut class: Option<Class> = None;
    let mut lines = text.lines().peekable();
    let mut inside = false;
    while let Some(line) = lines.next() {
        if line.starts_with("Classfile ") {
            all.extend(class.take());
            inside = false;
        } else if line == "{" {
            inside = true;
        } else if line.starts_with('}') {
            inside = false;
        } else if !inside {
            if let Some(name) = line.trim().strip_prefix("this_class:") {
                let name = name
                    .split("// ")
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .replace('/', ".");
                class = Some(Class {
                    name,
                    ..std::mem::take(&mut class).unwrap_or_default()
                });
            } else if let Some(flags) = line.strip_prefix("  flags:") {
                let class = class.get_or_insert_with(Class::default);
                class.is_interface = flags.contains("ACC_INTERFACE");
                class.is_final = flags.contains("ACC_FINAL");
                class.is_abstract = flags.contains("ACC_ABSTRACT");
            } else if let Some((how, names)) = line.split_once("// ")
                && let Some((_, names)) = names.split_once("=class ")
                && let Some((own, _)) = names.split_once(" of class ")
            {
                // `public static #32= #14 of #30;  // Callback=class android/a/Page$Callback of class android/a/Page`
                let own = own.replace('/', ".");
                if let Some(class) = class.as_mut().filter(|it| it.name == own) {
                    class.is_inner = !how.contains("static ") || how.contains("protected ");
                }
            } else if line.contains("class ") && line.starts_with(|it: char| it.is_lowercase())
                || line.contains("interface ")
            {
                let class = class.get_or_insert_with(Class::default);
                class.above = above(line);
                class.params = params(line);
            }
        } else if line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(';') {
            let mut body = vec![];
            while let Some(next) = lines.peek() {
                if !next.starts_with("    ") {
                    break;
                }
                body.push(lines.next().unwrap_or(""));
            }
            if let Some(class) = &mut class {
                member(class, line.trim(), &body);
            }
        }
    }
    all.extend(class);
    all
}

/// From `public class android.a.B<T> extends android.a.C<T> implements android.a.D, android.a.E`.
fn above(head: &str) -> Vec<String> {
    let mut depth = 0;
    let plain = head.chars().filter(|&it| {
        depth += i32::from(it == '<');
        let is_in = depth == 0;
        depth -= i32::from(it == '>');
        is_in
    });
    let plain: String = plain.map(|it| if it == ',' { ' ' } else { it }).collect();
    let words = plain
        .split_whitespace()
        .skip_while(|it| !matches!(*it, "extends" | "implements"));
    let names = words.filter(|it| !matches!(*it, "extends" | "implements"));
    names.map(str::to_string).collect()
}

/// `T` and `V` of `public class android.a.B<T extends android.a.C<T>, V> extends ..`
fn params(head: &str) -> Vec<String> {
    let words = head
        .split_once("class ")
        .or_else(|| head.split_once("interface "));
    let name = words.map_or("", |it| it.1);
    let end = name.find([' ', '<']).unwrap_or(name.len());
    let mut depth = 0;
    let mut all = String::new();
    for it in name[end..].chars() {
        match it {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 1 => all.push('\n'),
            _ if depth == 1 => all.push(it),
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    let first = |it: &str| it.split_whitespace().next().map(str::to_string);
    all.lines().filter_map(first).collect()
}

/// What every object has. Nobody waits for these.
const OF_ALL: [&str; 4] = [
    "toString()",
    "hashCode()",
    "equals(java.lang.Object)",
    "clone()",
];

/// The functions that Android can call in a class: its own and those that it has from what stands above it, each as the nearest one has it. None when
/// a class can't extend it, because one that is missing has types that nobody knows here.
pub fn calls(class: &Class, all: &[Class]) -> Option<Vec<Method>> {
    let mut found: Vec<Method> = vec![];
    let mut seen: Vec<(&str, &str, usize)> = vec![];
    let mut next = vec![class];
    while let Some(one) = next.pop() {
        for method in one.methods.iter().filter(|it| !it.is_made()) {
            let (name, count) = (&*method.name, method.inputs.len());
            // `compareTo(T)` of an interface is there as soon as the class has it for its own type.
            let is_open = method.is_generic || method.names_any(&one.params);
            let there = seen.iter().any(|&(other, types, many)| {
                other == name && (types == method.inputs_only() || is_open && many == count)
            });
            if there {
                continue;
            }
            seen.push((name, method.inputs_only(), count));
            // What a class keeps for itself isn't called by Android from outside, unless nobody has written it.
            let is_idle = method.is_protected && !method.is_abstract;
            if method.is_static || method.is_final || is_idle {
                continue;
            }
            let is_of_all = OF_ALL.contains(&&*method.key());
            if method.is_abstract && class.is_abstract && (is_open || is_of_all) {
                return None;
            }
            if !is_open && !is_of_all {
                found.push(method.clone());
            }
        }
        // The class before the interfaces, and what stands above it before those too.
        let above = one.above.iter().rev();
        next.extend(above.filter_map(|name| all.iter().find(|it| it.name == *name)));
    }
    Some(found)
}

/// A function is as sure about its inputs and its result as the one above that it takes the place of.
pub fn inherit(class: &mut Class, all: &[Class]) {
    let mut above = class.above.clone();
    while let Some(name) = above.pop() {
        let Some(other) = all.iter().find(|it| it.name == name) else {
            continue;
        };
        for method in &mut class.methods {
            let same =
                |it: &&Method| it.name == method.name && it.inputs_only() == method.inputs_only();
            let Some(first) = other.methods.iter().find(same) else {
                continue;
            };
            method.is_sure |= first.is_sure;
            for (input, first) in method.inputs.iter_mut().zip(&first.inputs) {
                input.is_sure |= first.is_sure && !input.is_nullable;
                input.is_nullable |= first.is_nullable && !input.is_sure;
            }
        }
        above.extend(other.above.iter().cloned());
    }
}

const MODIFIERS: [&str; 9] = [
    "public",
    "protected",
    "static",
    "final",
    "abstract",
    "default",
    "native",
    "synchronized",
    "strictfp",
];

fn member(class: &mut Class, head: &str, body: &[&str]) {
    let find = |key: &str| body.iter().find_map(|it| it.trim().strip_prefix(key));
    let (Some(descriptor), Some(flags)) = (find("descriptor: "), find("flags: ")) else {
        return;
    };
    let has = |flag: &str| flags.contains(flag);
    let (is_static, is_final) = (has("ACC_STATIC"), has("ACC_FINAL"));
    if has("ACC_SYNTHETIC") {
        return;
    }
    let Some(inputs) = descriptor.strip_prefix('(') else {
        let name = head.trim_end_matches(';').rsplit(' ').next().unwrap_or("");
        let Some((ty, _)) = Ty::read(descriptor) else {
            return;
        };
        if let Some(value) = find("ConstantValue: ").and_then(constant) {
            class.constants.push(Constant {
                name: name.into(),
                value,
            });
        } else if !has("ACC_PROTECTED") {
            class.fields.push(Field {
                name: name.into(),
                ty,
                is_static,
                is_final,
                since: None,
            });
        }
        return;
    };
    let Some((mut inputs, result)) = inputs.split_once(')') else {
        return;
    };
    let mut types = vec![];
    while let Some((ty, rest)) = (!inputs.is_empty()).then(|| Ty::read(inputs)).flatten() {
        types.push(ty);
        inputs = rest;
    }
    let Some((result, _)) = Ty::read(result) else {
        return;
    };
    let names = names(body, is_static);
    let notes = notes(body);
    let written = written(head);
    // The name stands right before the inputs.
    let before = head.split('(').next().unwrap_or("");
    let name = before.rsplit(' ').next().unwrap_or("");
    let name = if name == class.name { "new" } else { name };
    let count = types.len();
    let mut used: Vec<String> = vec![];
    let inputs = types.into_iter().enumerate().map(|(at, ty)| {
        let mut own = names
            .get(at)
            .cloned()
            .flatten()
            .unwrap_or_else(|| guess(name, count, &ty));
        let first = own.clone();
        let mut number = 2;
        while used.contains(&own) {
            own = format!("{first}{number}");
            number += 1;
        }
        used.push(own.clone());
        let note = |it: &str| {
            notes
                .iter()
                .any(|(place, note)| *place == Some(at) && note.ends_with(it))
        };
        Input {
            name: own,
            is_nullable: note(".Nullable"),
            is_sure: note(".NonNull"),
            ty,
        }
    });
    let inputs = inputs.collect();
    class.methods.push(Method {
        name: name.into(),
        inputs,
        result,
        is_sure: notes
            .iter()
            .any(|(place, note)| place.is_none() && note.ends_with(".NonNull")),
        written,
        is_static,
        is_abstract: has("ACC_ABSTRACT"),
        is_final,
        is_protected: has("ACC_PROTECTED"),
        is_generic: head
            .split_whitespace()
            .find(|it| !MODIFIERS.contains(it))
            .is_some_and(|it| it.starts_with('<')),
        since: None,
        descriptor: descriptor.into(),
    });
}

/// `int 1`, `String text/plain` and `boolean true`
fn constant(text: &str) -> Option<String> {
    let (kind, value) = text.split_once(' ')?;
    let value = value.trim();
    Some(match kind {
        "int" | "long" | "short" | "byte" => value.trim_end_matches('l').to_string(),
        "float" | "double" => {
            let value = value.trim_end_matches(['f', 'd']);
            value.parse::<f64>().ok().filter(|it| it.is_finite())?;
            if value.contains(['E', 'e']) {
                return None;
            }
            value.into()
        }
        "String" => {
            // `javap` writes what isn't plain in its own way.
            if value.contains('\\') || !value.is_ascii() {
                return None;
            }
            format!("\"{}\"", value.replace('"', "\\\"").replace('{', "\\{"))
        }
        _ => return None,
    })
}

/// The names of the inputs, where Android has kept them.
fn names(body: &[&str], is_static: bool) -> Vec<Option<String>> {
    let table = body
        .iter()
        .position(|it| it.trim() == "LocalVariableTable:");
    let Some(table) = table else {
        return vec![];
    };
    let rows = body[table + 2..]
        .iter()
        .map(|it| it.split_whitespace().collect::<Vec<_>>());
    let rows = rows.take_while(|it| it.len() == 5 && it[0].parse::<u32>().is_ok());
    let rows = rows.map(|it| it[3].to_string());
    rows.skip(usize::from(!is_static)).map(Some).collect()
}

/// For a function without code nobody knows the names.
fn guess(method: &str, count: usize, ty: &Ty) -> String {
    if count == 1 && method.starts_with("set") {
        return "to".into();
    }
    match ty {
        Ty::Bool => "yes".into(),
        Ty::Whole(_) => "number".into(),
        Ty::Part(_) => "amount".into(),
        Ty::Text | Ty::Sequence => "words".into(),
        Ty::Array(_) => "all".into(),
        Ty::Class(name) => {
            let short = super::short(name);
            let mut all = short.chars();
            all.next().map_or("value".into(), |it| {
                it.to_ascii_lowercase().to_string() + all.as_str()
            })
        }
        Ty::Void => "value".into(),
    }
}

/// The annotations: of an input by its number, or of the function.
fn notes(body: &[&str]) -> Vec<(Option<usize>, String)> {
    let mut place = None;
    let mut all = vec![];
    for line in body {
        let line = line.trim();
        if line.ends_with("ParameterAnnotations:") {
            place = Some(0);
        } else if line.ends_with("Annotations:") {
            place = None;
        } else if let Some(number) = line
            .strip_prefix("parameter ")
            .and_then(|it| it.strip_suffix(':'))
        {
            place = number.parse().ok();
        } else if line.starts_with("android.annotation.")
            || line.starts_with("androidx.annotation.Recently")
        {
            // `RecentlyNonNull` is `NonNull` that not every app had to know at first.
            let note = line.trim_end_matches('(').replace(".Recently", ".");
            all.push((place, note));
        }
    }
    all
}

/// The types of the inputs and of the result, as Java writes them.
fn written(head: &str) -> (Vec<String>, String) {
    let open = head.find('(').unwrap_or(head.len());
    let close = head.rfind(')').unwrap_or(head.len());
    let mut all = vec![];
    let (mut depth, mut from) = (0, open + 1);
    let inside = head.get(open + 1..close).unwrap_or("");
    for (at, it) in inside.char_indices() {
        match it {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                all.push(head[from..open + 1 + at].trim().to_string());
                from = open + 2 + at;
            }
            _ => {}
        }
    }
    if !inside.trim().is_empty() {
        all.push(head[from..close].trim().to_string());
    }
    // The result is the last word before the name, where a space inside `<..>` doesn't count.
    let (mut depth, mut from) = (0, 0);
    let before = head[..open].trim_end();
    let before = before.rsplit_once(' ').map_or("", |it| it.0);
    for (at, it) in before.char_indices() {
        match it {
            '<' => depth += 1,
            '>' => depth -= 1,
            ' ' if depth == 0 => from = at + 1,
            _ => {}
        }
    }
    (all, before[from..].to_string())
}

/// Writes down since when each function is there, when some phones are older.
pub fn since(class: &mut Class, versions: &str) {
    let name = class.name.replace('.', "/");
    let Some(from) = versions.find(&format!("<class name=\"{name}\"")) else {
        return;
    };
    let text = &versions[from..];
    let text = &text[..text.find("</class>").unwrap_or(text.len())];
    let level = |line: &str| -> Option<u32> {
        let value = line.split("since=\"").nth(1)?;
        value.split(['"', '.']).next()?.parse().ok()
    };
    let whole = text.lines().next().and_then(level).unwrap_or(1);
    let find = |kind: &str, name: &str| {
        let name = name.replace('<', "&lt;").replace('>', "&gt;");
        let start = format!("<{kind} name=\"{name}\"");
        let line = text.lines().find(|it| it.trim_start().starts_with(&start));
        let since = line.and_then(level).unwrap_or(whole).max(whole);
        (since > OLDEST).then_some(since)
    };
    for method in &mut class.methods {
        let name = if method.name == "new" {
            "<init>"
        } else {
            &method.name
        };
        method.since = find("method", &format!("{name}{}", method.descriptor));
    }
    for field in &mut class.fields {
        field.since = find("field", &field.name);
    }
}
