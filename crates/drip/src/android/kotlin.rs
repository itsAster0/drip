//! Classes that Android asks an app to extend. A script can fill in an interface by itself, but a class needs one in the APK.

use super::read::{self, Class, Method, Ty};
use super::{AND, short};
use std::collections::BTreeSet;
use std::fmt::Write;

/// How a script can make it when there is a class for it in the APK: `(int)`, or nothing for a constructor that needs nothing from a script.
pub fn ways(class: &Class, all: &[Class]) -> Vec<String> {
    if class.makers().next().is_none() {
        return vec![];
    }
    let fits = class.params.is_empty()
        && !NOT_THESE.contains(&&*class.name)
        && !above(class, all).iter().any(|it| NOT_THESE.contains(it))
        && read::calls(class, all).is_some();
    let makers = class.makers().filter(|_| fits);
    let mut ways: Vec<String> = makers.map(way).collect();
    if class.makers().any(Method::is_usual) && fits {
        ways.push(String::new());
    }
    ways.retain(|it| it != "()");
    ways
}

/// `(int)`
fn way(maker: &Method) -> String {
    maker.key().split_off("new".len())
}

/// Kotlin has its own form of the first ones, with other functions. And Android itself makes the last ones, from the manifest.
const NOT_THESE: [&str; 7] = [
    "java.lang.Throwable",
    "java.lang.CharSequence",
    "java.lang.Number",
    "java.lang.Iterable",
    "java.util.Map",
    "android.content.Context",
    "android.content.ContentProvider",
];

/// The names of all that stands above a class.
fn above<'c>(class: &'c Class, all: &'c [Class]) -> Vec<&'c str> {
    let mut found: Vec<&str> = class.above.iter().map(String::as_str).collect();
    let mut at = 0;
    while let Some(name) = found.get(at) {
        if let Some(class) = all.iter().find(|it| it.name == *name) {
            found.extend(class.above.iter().map(String::as_str));
        }
        at += 1;
    }
    found
}

/// A class in the APK: what it extends, the interfaces that it has besides, and how scripts make it.
struct Fill<'n> {
    class: &'n str,
    also: Vec<&'n str>,
    /// The whole text of each, and its constructor such as `(int)`
    ways: Vec<(&'n str, &'n str)>,
}

/// One for all that differ only in how they're made.
fn fills(names: &[String]) -> Vec<Fill<'_>> {
    let mut all: Vec<Fill> = vec![];
    for name in names {
        let mut parts = name.split(AND);
        let first = parts.next().unwrap_or("");
        let (class, way) = first.split_at(first.find('(').unwrap_or(first.len()));
        let also: Vec<&str> = parts.collect();
        match all
            .iter_mut()
            .find(|it| it.class == class && it.also == also)
        {
            Some(fill) => fill.ways.push((name, way)),
            None => all.push(Fill {
                class,
                also,
                ways: vec![(name, way)],
            }),
        }
    }
    all
}

/// A file with an `object` that makes each of these: `Extended` in the plugin `os`, and `More` for what an app fills in besides.
pub fn extended(
    first: &str,
    object: &str,
    names: &[String],
    all: &[Class],
) -> Result<String, String> {
    let mut taken = BTreeSet::new();
    let mut makers = vec![];
    let mut out = String::new();
    for fill in fills(names) {
        let find = |name: &str| {
            let class = all.iter().find(|it| it.name == name);
            class.ok_or_else(|| format!("Android has no class `{name}`"))
        };
        let class = find(fill.class)?;
        for name in &fill.also {
            let one = find(name)?;
            if !one.is_interface || !one.params.is_empty() {
                return Err(format!(
                    "A script can't fill in `{name}` besides `{}`: only an interface without a `<..>`",
                    fill.class
                ));
            }
        }
        // As if somebody had written it by hand: a class that has nothing yet.
        let whole = Class {
            above: [fill.class]
                .iter()
                .chain(&fill.also)
                .map(ToString::to_string)
                .collect(),
            is_abstract: class.is_abstract || !fill.also.is_empty(),
            ..Class::default()
        };
        let usable = class.makers().next().is_some() && class.params.is_empty();
        let calls = read::calls(&whole, all).filter(|_| usable);
        let Some(calls) = calls else {
            return Err(format!(
                "A script can't fill in `{}`: only a class that isn't `final`, with a constructor that an app can call\n  \
                 Fix: write a plugin with native code for it. An interface needs nothing",
                fill.class
            ));
        };
        let mut name = format!("{object}{}", short(fill.class));
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        let above: Vec<String> = whole.above.iter().map(|it| it.replace('$', ".")).collect();
        // One that Android calls while it's still being made can't pass anything on yet, and `to` is null until then.
        _ = writeln!(
            out,
            "\nprivate class {name} : {} {{\n    private val to: Listening?",
            above.join(", ")
        );
        for (whole, way) in &fill.ways {
            let usual = |it: &&Method| way.is_empty() && it.is_usual();
            let found = class
                .makers()
                .filter(|it| self::way(it) == *way || usual(it));
            // The one without inputs, when there are two.
            let maker = found.min_by_key(|it| it.inputs.len());
            let Some(maker) = maker else {
                return Err(format!("`{}` has no constructor `{way}`", fill.class));
            };
            let whole = whole.replace('$', "\\$");
            if way.is_empty() {
                let given = match maker.inputs.is_empty() {
                    true => "",
                    false => "android.os.Handler(android.os.Looper.getMainLooper())",
                };
                _ = writeln!(
                    out,
                    "    constructor(to: Listening) : super({given}) {{ this.to = to }}"
                );
                makers.push(format!("        \"{whole}\" -> {name}(to)\n"));
                continue;
            }
            let (takes, given) = inputs(maker);
            _ = writeln!(
                out,
                "    constructor(to: Listening, {takes}) : super({given}) {{ this.to = to }}"
            );
            let given = maker.inputs.iter().zip(&maker.written.0).enumerate();
            let given = given.map(|(at, (input, written))| match written.strip_suffix("...") {
                Some(of) => format!("*(v[{at}] as {})", kotlin(&format!("{of}[]"))),
                None => format!(
                    "v[{at}] as {}{}",
                    kotlin(written),
                    nullable(&input.ty, input.is_sure)
                ),
            });
            let given: Vec<String> = given.collect();
            makers.push(format!(
                "        \"{whole}\" -> {name}(to, {})\n",
                given.join(", ")
            ));
        }
        // Two that stand above it can have the same function, and Kotlin wants to know which one is meant.
        let has: Vec<(&str, BTreeSet<String>)> = whole
            .above
            .iter()
            .filter(|_| !fill.also.is_empty())
            .filter_map(|it| {
                let calls = read::calls(all.iter().find(|one| one.name == *it)?, all)?;
                Some((&**it, calls.iter().map(Method::key).collect()))
            })
            .collect();
        for method in &calls {
            let from = has.iter().find(|it| it.1.contains(&method.key()));
            let from = from.map_or(String::new(), |it| format!("<{}>", it.0.replace('$', ".")));
            self::method(&mut out, method, &from);
        }
        out += "}\n";
    }
    Ok(format!(
        "{first}\
         @file:Suppress(\"DEPRECATION\", \"OVERRIDE_DEPRECATION\", \"RedundantNullableReturnType\", \"UNCHECKED_CAST\", \"USELESS_CAST\", \"NewApi\", \"UNUSED_PARAMETER\", \"PLATFORM_CLASS_MAPPED_TO_KOTLIN\")\n\n\
         package plugin.os\n\n\
         /** Android makes an interface from a script, but not a class. These pass on what Android calls. */\n\
         internal object {object} {{\n    fun make(name: String, to: Listening, v: Array<Any?>): Any? = when (name) {{\n{}        else -> null\n    }}\n}}\n{out}",
        makers.concat()
    ))
}

/// Whether Kotlin has to say that it can be null.
fn nullable(ty: &Ty, is_sure: bool) -> &'static str {
    let plain = matches!(ty, Ty::Bool | Ty::Whole(_) | Ty::Part(_) | Ty::Void);
    if plain || is_sure { "" } else { "?" }
}

/// The inputs of a function in Kotlin, and how it passes them on.
fn inputs(method: &Method) -> (String, String) {
    let mut inputs = vec![];
    let mut given = vec![];
    for (at, (input, written)) in method.inputs.iter().zip(&method.written.0).enumerate() {
        match written.strip_suffix("...") {
            Some(of) => {
                inputs.push(format!("vararg v{at}: {}", kotlin(of)));
                given.push(format!("*v{at}"));
            }
            None => {
                let nullable = nullable(&input.ty, input.is_sure);
                inputs.push(format!("v{at}: {}{nullable}", kotlin(written)));
                given.push(format!("v{at}"));
            }
        }
    }
    (inputs.join(", "), given.join(", "))
}

/// `from` says whose function it is, when more than one has it.
fn method(out: &mut String, method: &Method, from: &str) {
    let (inputs, given) = inputs(method);
    let all: Vec<String> = (0..method.inputs.len())
        .map(|at| format!("v{at}"))
        .collect();
    let all = match all.is_empty() {
        true => "emptyArray()".into(),
        false => format!("arrayOf({})", all.join(", ")),
    };
    let name = match KEPT.contains(&&*method.name) {
        true => format!("`{}`", method.name),
        false => method.name.clone(),
    };
    let key = method.key().replace('$', "\\$");
    let is_nothing = method.result == Ty::Void;
    let class = match is_nothing {
        true => "Void.TYPE".into(),
        false => format!("{}::class.java", bare(&method.result)),
    };
    let above = match (method.is_abstract, is_nothing) {
        (true, true) => String::new(),
        (true, false) => format!("Listening.zero({class})"),
        _ => format!("super{from}.{name}({given})"),
    };
    let call = format!("to.called(\"{key}\", {all}, {class}) {{ {above} }}");
    if is_nothing {
        _ = writeln!(
            out,
            "    override fun {name}({inputs}) {{\n        {call}\n    }}"
        );
    } else {
        let ty = kotlin(&method.written.1);
        let ty = format!("{ty}{}", nullable(&method.result, method.is_sure));
        _ = writeln!(
            out,
            "    override fun {name}({inputs}): {ty} =\n        {call} as {ty}"
        );
    }
}

/// Words of Kotlin that a function in Java can have as its name.
const KEPT: [&str; 7] = ["object", "in", "is", "as", "when", "fun", "val"];

/// Without what is in `<..>`, for `::class`.
fn bare(ty: &Ty) -> String {
    match ty {
        Ty::Array(of) => match &**of {
            Ty::Bool | Ty::Whole(_) | Ty::Part(_) => kotlin(&ty.java()),
            of => format!("Array<{}>", kotlin(&of.java())),
        },
        ty => named(&ty.java()),
    }
}

/// A type as Java writes it, in Kotlin.
fn kotlin(ty: &str) -> String {
    let ty = ty.trim();
    if let Some(of) = ty.strip_suffix("[]") {
        return match of {
            "boolean" => "BooleanArray".into(),
            "byte" => "ByteArray".into(),
            "short" => "ShortArray".into(),
            "int" => "IntArray".into(),
            "long" => "LongArray".into(),
            "char" => "CharArray".into(),
            "float" => "FloatArray".into(),
            "double" => "DoubleArray".into(),
            of => format!("Array<{}>", kotlin(of)),
        };
    }
    if ty == "?" {
        return "*".into();
    }
    if let Some(of) = ty.strip_prefix("? extends ") {
        return format!("out {}", kotlin(of));
    }
    if let Some(of) = ty.strip_prefix("? super ") {
        return format!("in {}", kotlin(of));
    }
    if let Some((name, inside)) = ty.split_once('<') {
        let inside = inside.strip_suffix('>').unwrap_or(inside);
        let (mut depth, mut from) = (0, 0);
        let mut all = vec![];
        for (at, it) in inside.char_indices() {
            match it {
                '<' => depth += 1,
                '>' => depth -= 1,
                ',' if depth == 0 => {
                    all.push(kotlin(&inside[from..at]));
                    from = at + 1;
                }
                _ => {}
            }
        }
        all.push(kotlin(&inside[from..]));
        return format!("{}<{}>", named(name), all.join(", "));
    }
    // Java lets one leave out the `<..>`.
    match ty {
        "java.lang.Class"
        | "java.util.Enumeration"
        | "java.util.Collection"
        | "java.util.List"
        | "java.util.Set"
        | "java.util.Iterator"
        | "java.lang.Iterable"
        | "android.animation.TypeEvaluator"
        | "android.widget.AdapterView" => format!("{}<*>", named(ty)),
        "java.util.Map" => format!("{}<*, *>", named(ty)),
        ty => named(ty),
    }
}

/// The name of a class, in Kotlin.
fn named(ty: &str) -> String {
    match ty {
        "boolean" | "java.lang.Boolean" => "Boolean".into(),
        "byte" | "java.lang.Byte" => "Byte".into(),
        "short" | "java.lang.Short" => "Short".into(),
        "int" | "java.lang.Integer" => "Int".into(),
        "long" | "java.lang.Long" => "Long".into(),
        "char" | "java.lang.Character" => "Char".into(),
        "float" | "java.lang.Float" => "Float".into(),
        "double" | "java.lang.Double" => "Double".into(),
        "void" => "Unit".into(),
        "java.lang.Object" => "Any".into(),
        "java.lang.String" => "String".into(),
        "java.lang.CharSequence" => "CharSequence".into(),
        "java.lang.Number" => "Number".into(),
        "java.lang.Throwable" => "Throwable".into(),
        "java.lang.annotation.Annotation" => "Annotation".into(),
        "java.lang.Iterable" => "MutableIterable".into(),
        "java.util.Iterator" => "MutableIterator".into(),
        "java.util.Map$Entry" | "java.util.Map.Entry" => "MutableMap.MutableEntry".into(),
        "java.lang.Class" => "Class".into(),
        "java.util.List" => "MutableList".into(),
        "java.util.Map" => "MutableMap".into(),
        "java.util.Set" => "MutableSet".into(),
        "java.util.Collection" => "MutableCollection".into(),
        name => name.replace('$', "."),
    }
}
