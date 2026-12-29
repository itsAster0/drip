//! Classes that Android asks an app to extend. A script can fill in an interface by itself, but a class needs one in the APK.

use super::read::{Class, Method, Ty};
use super::{FIRST, short};
use std::collections::BTreeSet;
use std::fmt::Write;

/// `plugins/os/native/Extended.kt`
pub fn extended(classes: &[Class]) -> String {
    let mut taken = BTreeSet::new();
    let mut names = vec![];
    let mut out = String::new();
    for class in classes.iter().filter(|it| !it.is_interface) {
        let Some(made) = made(class) else {
            continue;
        };
        let mut name = format!("Told{}", short(&class.name));
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        let above = class.name.replace('$', ".");
        _ = writeln!(
            out,
            "\nprivate class {name}(private val to: Listening) : {above}({made}) {{"
        );
        for method in &class.methods {
            // What a class keeps for itself isn't called by Android from outside, unless nobody has written it.
            let idle = method.is_protected && !method.is_abstract;
            if method.is_static || method.is_final || method.is_made() || idle {
                continue;
            }
            self::method(&mut out, method);
        }
        out += "}\n";
        names.push(format!(
            "        \"{}\" to ::{name},\n",
            class.name.replace('$', "\\$")
        ));
    }
    format!(
        "{FIRST} from Android's own classes. A change here is lost.\n\
         @file:Suppress(\"DEPRECATION\", \"OVERRIDE_DEPRECATION\", \"RedundantNullableReturnType\", \"UNCHECKED_CAST\", \"USELESS_CAST\", \"NewApi\", \"PLATFORM_CLASS_MAPPED_TO_KOTLIN\")\n\n\
         package plugin.os\n\n\
         /** Android makes an interface from a script, but not a class. These pass on what Android calls. */\n\
         internal object Extended {{\n    val all: Map<String, (Listening) -> Any> = mapOf(\n{}    )\n}}\n{out}",
        names.concat()
    )
}

/// What the constructor of the class gets.
fn made(class: &Class) -> Option<&'static str> {
    let mut all = class.methods.iter().filter(|it| it.is_made());
    let takes = |it: &Method| it.inputs.iter().map(|it| it.ty.java()).collect::<Vec<_>>();
    let all: Vec<Vec<String>> = all.by_ref().map(takes).collect();
    if class.is_final {
        None
    } else if all.iter().any(Vec::is_empty) {
        Some("")
    } else if all.iter().any(|it| *it == ["android.os.Handler"]) {
        Some("android.os.Handler(android.os.Looper.getMainLooper())")
    } else {
        None
    }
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
    let name = &method.name;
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

/// Without what is in `<..>`, for `::class`.
fn bare(ty: &Ty) -> String {
    match ty {
        Ty::Array(of) => match &**of {
            Ty::Bool | Ty::Whole(_) | Ty::Part(_) => kotlin(&ty.java()),
            of => format!("Array<{}>", bare(of)),
        },
        ty => kotlin(&ty.java()),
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
        return format!("{}<{}>", kotlin(name), all.join(", "));
    }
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
        "java.util.List" => "MutableList".into(),
        "java.util.Map" => "MutableMap".into(),
        "java.util.Set" => "MutableSet".into(),
        "java.util.Collection" => "MutableCollection".into(),
        name => name.replace('$', "."),
    }
}
