//! Classes that Android asks an app to extend. A script can fill in an interface by itself, but a class needs one in the APK.

use super::read::{self, Class, Method, Ty};
use super::short;
use std::collections::BTreeSet;
use std::fmt::Write;

/// Whether a script can fill it in, when there is a class for it in the APK.
pub fn fits(class: &Class, all: &[Class]) -> bool {
    class.made().is_some()
        && class.params.is_empty()
        && !NOT_THESE.contains(&&*class.name)
        && !above(class, all).iter().any(|it| NOT_THESE.contains(it))
        && read::calls(class, all).is_some_and(|it| !it.is_empty())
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

/// A file with an `object` that makes each of these: `Extended` in the plugin `os`, and `More` for what an app fills in besides.
pub fn extended(first: &str, object: &str, classes: &[Class]) -> Result<String, String> {
    let mut taken = BTreeSet::new();
    let mut names = vec![];
    let mut out = String::new();
    for class in classes {
        let (Some(made), Some(calls)) = (class.made(), &class.calls) else {
            return Err(format!(
                "A script can't fill in `{}`: only a class that isn't `final`, with a constructor without inputs\n  \
                 Fix: write a plugin with native code for it. An interface needs nothing",
                class.name
            ));
        };
        let mut name = short(&class.name).to_string();
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        let above = class.name.replace('$', ".");
        // One that Android calls while it's still being made can't pass anything on yet.
        _ = writeln!(
            out,
            "\nprivate class {object}{name}(private val to: Listening?) : {above}({made}) {{"
        );
        for method in calls {
            self::method(&mut out, method);
        }
        out += "}\n";
        names.push(format!(
            "        \"{}\" to ::{object}{name},\n",
            class.name.replace('$', "\\$")
        ));
    }
    Ok(format!(
        "{first}\
         @file:Suppress(\"DEPRECATION\", \"OVERRIDE_DEPRECATION\", \"RedundantNullableReturnType\", \"UNCHECKED_CAST\", \"USELESS_CAST\", \"NewApi\", \"PLATFORM_CLASS_MAPPED_TO_KOTLIN\")\n\n\
         package plugin.os\n\n\
         /** Android makes an interface from a script, but not a class. These pass on what Android calls. */\n\
         internal object {object} {{\n    val all: Map<String, (Listening) -> Any> = mapOf(\n{}    )\n}}\n{out}",
        names.concat()
    ))
}

fn method(out: &mut String, method: &Method) {
    let nullable = |is_plain: bool, is_sure: bool| if is_plain || is_sure { "" } else { "?" };
    let plain = |ty: &Ty| matches!(ty, Ty::Bool | Ty::Whole(_) | Ty::Part(_) | Ty::Void);
    let mut inputs = vec![];
    let mut given = vec![];
    for (at, (input, written)) in method.inputs.iter().zip(&method.written.0).enumerate() {
        let is_many = written.ends_with("...");
        let ty = match is_many {
            true => kotlin(written.trim_end_matches("...")),
            false => kotlin(written),
        };
        let many = if is_many { "vararg " } else { "" };
        inputs.push(format!(
            "{many}v{at}: {ty}{}",
            nullable(plain(&input.ty) || is_many, input.is_sure)
        ));
        given.push(format!("{}v{at}", if is_many { "*" } else { "" }));
    }
    let (inputs, given_all) = (inputs.join(", "), given.join(", "));
    let all: Vec<String> = (0..given.len()).map(|at| format!("v{at}")).collect();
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
        _ => format!("super.{name}({given_all})"),
    };
    let call = format!("to.called(\"{key}\", {all}, {class}) {{ {above} }}");
    if is_nothing {
        _ = writeln!(
            out,
            "    override fun {name}({inputs}) {{\n        {call}\n    }}"
        );
    } else {
        let ty = kotlin(&method.written.1);
        let ty = format!("{ty}{}", nullable(plain(&method.result), method.is_sure));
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
        "java.lang.Class" | "java.util.Enumeration" | "android.animation.TypeEvaluator" => {
            format!("{}<*>", named(ty))
        }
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
