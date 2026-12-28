//! The file in Rust, which is built into the library of the phone. `crates/drip-plugin` has what it uses.

use super::*;

const TAKEN: [&str; 45] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type",
    "unsafe", "use", "where", "while", "abstract", "box", "yield",
    // What the interfaces themselves use.
    "call", "number", "to",
];

struct Names<'n> {
    typed: &'n App,
    native: &'n Native,
}

impl Names<'_> {
    fn named(&self, at: usize) -> String {
        let decl = &self.typed.decls[self.native.types[at].decl];
        format!(
            "crate::plugin::{}::{}",
            free(&self.typed.files[decl.file].name, &TAKEN),
            decl.name
        )
    }

    fn ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Nil => "()".into(),
            Ty::Int => "i64".into(),
            Ty::Num => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Text => "::std::string::String".into(),
            Ty::List(of) => format!("::std::vec::Vec<{}>", self.ty(of)),
            Ty::Map(key, of) => format!("::drip_plugin::Map<{}, {}>", self.ty(key), self.ty(of)),
            Ty::Maybe(of) => format!("::std::option::Option<{}>", self.ty(of)),
            Ty::Error => "::drip_plugin::Error".into(),
            Ty::Image => "::drip_plugin::Image".into(),
            Ty::Named(at) => self.named(*at),
        }
    }

    /// The type of a field. One that leads back to its own type needs a `Box`.
    fn field(&self, inside: usize, ty: &Ty) -> String {
        match ty {
            Ty::Maybe(of) => format!("::std::option::Option<{}>", self.field(inside, of)),
            Ty::Named(at) if self.leads(*at, inside, &mut BTreeSet::new()) => {
                format!("::std::boxed::Box<{}>", self.named(*at))
            }
            ty => self.ty(ty),
        }
    }

    /// Whether a value of `from` can hold one of `to`, without a list between them.
    fn leads(&self, from: usize, to: usize, seen: &mut BTreeSet<usize>) -> bool {
        if from == to {
            return true;
        }
        if !seen.insert(from) {
            return false;
        }
        let all: Vec<&Ty> = match &self.native.types[from].is {
            Is::Handle => vec![],
            Is::Record(fields) => fields.iter().map(|it| &it.1).collect(),
            Is::Enum { cases, .. } => cases.iter().flat_map(|it| &it.1).map(|it| &it.1).collect(),
        };
        all.into_iter().any(|mut ty| {
            while let Ty::Maybe(of) = ty {
                ty = of;
            }
            matches!(ty, Ty::Named(at) if self.leads(*at, to, seen))
        })
    }
}

pub fn plugins(typed: &App, native: &Native, code: &Code) -> Result<String, String> {
    let names = Names { typed, native };
    let mut out = format!(
        "{FIRST}\n/// The types and effects of the plugins.\n#[allow(dead_code)]\npub mod plugin {{\n"
    );
    for (file, group) in groups(typed, native) {
        out += &format!("    pub mod {} {{\n", free(&typed.files[file].name, &TAKEN));
        for at in group.types {
            named(&mut out, &names, at);
        }
        for effect in group.effects {
            interface(&mut out, &names, effect);
        }
        out += "    }\n";
    }
    out += "}\n\n/// The code of the plugins.\nmod native {\n";
    let files: BTreeSet<usize> = code.rust.values().copied().collect();
    let module = |file: usize| free(&typed.files[file].name, &TAKEN);
    for file in files {
        let path = code.folders[&file].join("lib.rs");
        let path =
            std::path::absolute(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        out += &format!(
            "    #[path = {:?}]\n    pub mod {};\n",
            path.display().to_string(),
            module(file)
        );
    }
    out += "}\n\n/// The plugins in Rust of this app.\npub struct Plugins {\n    app: ::drip_plugin::App,\n";
    let class = |effect: &Effect| {
        format!(
            "native::{}::{}Answer",
            module(code.rust[&effect.id]),
            typed.decls[effect.id].name
        )
    };
    for (at, effect) in native.effects.iter().enumerate() {
        out += &format!("    answer{at}: Option<{}>,\n", class(effect));
    }
    out += "}\n\nimpl Plugins {\n    pub fn new(app: ::drip_plugin::App) -> Self {\n        ";
    let early = |it: &(usize, &_)| is_early(typed, it.1, code);
    let early: Vec<_> = native.effects.iter().enumerate().filter(early).collect();
    out += if early.is_empty() {
        ""
    } else {
        "let mut all = "
    };
    out += "Plugins {\n            app,\n";
    for at in 0..native.effects.len() {
        out += &format!("            answer{at}: None,\n");
    }
    out += "        }";
    for (at, effect) in &early {
        let (name, class) = (&typed.decls[effect.id].name, class(effect));
        out += &format!(
            ";\n        let app = all.app.clone();\n        app.told({name:?}, || all.answer{at} = Some({class}::new(app.clone())))"
        );
    }
    out += if early.is_empty() {
        ""
    } else {
        ";\n        all"
    };
    out += "\n    }\n}\n\nimpl ::drip_plugin::Plugins for Plugins {\n    \
            #[allow(unused_variables, unused_mut, unreachable_code, clippy::match_single_binding)]\n    \
            fn asked(&mut self, call: u64, effect: &str, inputs: &[::drip_plugin::Value]) -> bool {\n        \
            let (app, mut from) = (self.app.clone(), ::drip_plugin::Slots(inputs));\n        match effect {\n";
    for (at, effect) in native.effects.iter().enumerate() {
        let (name, class) = (&typed.decls[effect.id].name, class(effect));
        let file = module(typed.decls[effect.id].file);
        for call in &effect.calls {
            let path = format!("{}.{}", typed.path(effect.id), call.name);
            let mut inputs = vec![format!(
                "self.answer{at}.get_or_insert_with(|| {class}::new(app.clone()))"
            )];
            let start = match call.how {
                How::Told => "told(effect, || ".to_string(),
                How::Waits | How::Fails => {
                    inputs.push("call".into());
                    let how = if call.how == How::Fails {
                        "tries"
                    } else {
                        "starts"
                    };
                    format!(
                        "{how}::<{}>(call, effect, {}, |call| ",
                        names.ty(&call.result),
                        call.opens
                    )
                }
            };
            inputs.extend(
                call.inputs
                    .iter()
                    .map(|(_, ty)| format!("from.read::<{}>()", names.ty(ty))),
            );
            out += &format!(
                "            {path:?} => app.{start}{{\n                crate::plugin::{file}::{name}::{}({})\n            }}),\n",
                free(&call.name, &TAKEN),
                inputs.join(", ")
            );
        }
    }
    out += "            _ => return false,\n        }\n        true\n    }\n";
    if native.effects.iter().any(|it| !it.events.is_empty()) {
        out += "\n    #[allow(unused_variables, unused_mut, unreachable_code, clippy::match_single_binding)]\n    \
                fn listening(&mut self, event: &str, yes: bool) -> bool {\n        \
                let app = self.app.clone();\n        match event {\n";
        for (at, effect) in native.effects.iter().enumerate() {
            if effect.events.is_empty() {
                continue;
            }
            let (name, class) = (&typed.decls[effect.id].name, class(effect));
            let file = module(typed.decls[effect.id].file);
            let path = typed.path(effect.id);
            for (event, _) in &effect.events {
                let full = format!("{path}.{event}");
                let qualified = format!("{name}.{event}");
                out += &format!(
                    "            {full:?} => app.told({qualified:?}, || {{\n                \
                     crate::plugin::{file}::{name}::listening(\n                    \
                     self.answer{at}.get_or_insert_with(|| {class}::new(app.clone())),\n                    \
                     {qualified:?},\n                    yes,\n                )\n            }}),\n"
                );
            }
        }
        out += "            _ => return false,\n        }\n        true\n    }\n";
    }
    Ok(out + "}\n")
}

fn named(out: &mut String, names: &Names, at: usize) {
    let of = &names.native.types[at];
    let name = &names.typed.decls[of.decl].name;
    let kind = |size: usize, empty: bool, read: &str, write: &str, zeros: &str| {
        format!(
            "\n        impl ::drip_plugin::Kind for {name} {{\n            const SIZE: usize = {size};\n            \
             const EMPTY: bool = {empty};\n            fn read(from: &mut ::drip_plugin::Slots) -> Self {{\n{read}            }}\n            \
             fn write(self, to: &mut ::std::vec::Vec<::drip_plugin::Value>) {{\n{write}            }}\n            \
             fn zeros(to: &mut ::std::vec::Vec<::drip_plugin::Value>) {{\n                {zeros}\n            }}\n        }}\n"
        )
    };
    let nil = "to.push(::drip_plugin::Value::Nil);";
    match &of.is {
        Is::Handle => {
            *out += &format!(
                "\n        /// Something that a plugin keeps open.\n        \
                 #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]\n        pub struct {name} {{\n            \
                 pub number: u64,\n        }}\n"
            );
            *out += &kind(
                1,
                false,
                &format!("                {name} {{ number: from.read::<i64>() as u64 }}\n"),
                "                to.push(::drip_plugin::Value::Int(self.number as i64));\n",
                "to.push(::drip_plugin::Value::Int(0));",
            );
        }
        Is::Record(fields) => {
            *out += &format!(
                "\n        #[derive(Clone, PartialEq, Debug)]\n        pub struct {name} {{\n"
            );
            let (mut read, mut write) = (String::new(), String::new());
            for (field, ty) in fields {
                let field = free(field, &TAKEN);
                *out += &format!("            pub {field}: {},\n", names.field(at, ty));
                read += &format!("                    {field}: from.read(),\n");
                write += &format!(
                    "                ::drip_plugin::Kind::write(self.{field}, &mut all);\n"
                );
            }
            *out += "        }\n";
            *out += &kind(
                1,
                true,
                &format!(
                    "                let mut from = from.record();\n                {name} {{\n{read}                }}\n"
                ),
                &format!(
                    "                let mut all = ::std::vec::Vec::new();\n{write}                \
                     to.push(::drip_plugin::Value::Record(all));\n"
                ),
                nil,
            );
        }
        Is::Enum {
            boxed,
            slots,
            cases,
        } => {
            *out += &format!(
                "\n        #[derive(Clone, PartialEq, Debug)]\n        pub enum {name} {{\n"
            );
            let (mut read, mut write) = (String::new(), String::new());
            for (number, case) in cases.iter().enumerate() {
                let values: Vec<String> =
                    names_of(case).iter().map(|it| free(it, &TAKEN)).collect();
                let (mut types, mut from) = (vec![], vec![]);
                let mut puts = String::new();
                for (value, (_, ty, at_slots)) in values.iter().zip(&case.1) {
                    let slots = places(at_slots);
                    let slots = slots.trim_start_matches(", ");
                    types.push(format!("{value}: {}", names.field(at, ty)));
                    from.push(format!("{value}: all.get(&[{slots}])"));
                    puts += &format!("                        all.put(&[{slots}], {value});\n");
                }
                let inside = |all: &[String]| {
                    if all.is_empty() {
                        String::new()
                    } else {
                        format!(" {{ {} }}", all.join(", "))
                    }
                };
                *out += &format!("            {}{},\n", case.0, inside(&types));
                read += &format!(
                    "                    {number} => {name}::{}{},\n",
                    case.0,
                    inside(&from)
                );
                write += &format!(
                    "                    {name}::{}{} => {{\n                        all.case({number});\n{puts}                    }}\n",
                    case.0,
                    inside(&values)
                );
            }
            *out += "        }\n";
            let zeros: Vec<&str> = slots.iter().map(|it| zero(*it)).collect();
            let zeros = format!("[{}]", zeros.join(", "));
            *out += &kind(
                if *boxed { 1 } else { slots.len() },
                *boxed,
                &format!(
                    "                let all = ::drip_plugin::Shared::read(from, {boxed}, {});\n                \
                     match all.is_case() {{\n{read}                    _ => ::drip_plugin::wrong(),\n                }}\n",
                    slots.len()
                ),
                &format!(
                    "                let mut all = ::drip_plugin::Shared::new({zeros}.into());\n                match self {{\n{write}                }}\n                \
                     all.write(to, {boxed});\n"
                ),
                &if *boxed {
                    nil.to_string()
                } else {
                    format!("to.extend({zeros});")
                },
            );
        }
    }
}

fn zero(of: Zero) -> &'static str {
    match of {
        Zero::Int => "::drip_plugin::Value::Int(0)",
        Zero::Num => "::drip_plugin::Value::Num(0.0)",
        Zero::Bool => "::drip_plugin::Value::Bool(false)",
        Zero::Text => "::drip_plugin::Value::Text(::std::string::String::new())",
        Zero::List => "::drip_plugin::Value::List(::std::vec::Vec::new())",
        Zero::Map => "::drip_plugin::Value::Map(::std::vec::Vec::new())",
        Zero::Nil => "::drip_plugin::Value::Nil",
    }
}

fn interface(out: &mut String, names: &Names, effect: &Effect) {
    let name = &names.typed.decls[effect.id].name;
    *out += &format!(
        "\n        /// What does it is called `{name}Answer`, and has a `new(app: App)`.\n        pub trait {name} {{\n"
    );
    for call in &effect.calls {
        let mut all = vec!["&mut self".to_string()];
        match call.how {
            How::Told => {}
            How::Waits => all.push(format!(
                "call: ::drip_plugin::Call<{}>",
                names.ty(&call.result)
            )),
            How::Fails => all.push(format!(
                "call: ::drip_plugin::Tries<{}>",
                names.ty(&call.result)
            )),
        }
        all.extend(
            call.inputs
                .iter()
                .map(|(name, ty)| format!("{}: {}", free(name, &TAKEN), names.ty(ty))),
        );
        *out += &format!(
            "            fn {}({});\n",
            free(&call.name, &TAKEN),
            all.join(", ")
        );
    }
    if !effect.events.is_empty() {
        *out += "\n            /// Whether any visible script listens to `event` (e.g. `Sensors.light`).\n            \
                 fn listening(&mut self, _event: &str, _yes: bool) {}\n";
    }
    *out += "        }\n";
    if effect.events.is_empty() {
        return;
    }
    let path = names.typed.path(effect.id);
    *out += &format!(
        "\n        /// What an `on {name}` in a script waits for.\n        pub struct {name}Events(pub ::drip_plugin::App);\n\n        \
         impl {name}Events {{\n"
    );
    for (event, ty) in &effect.events {
        let called = free(event, &TAKEN);
        *out += &match ty {
            Ty::Nil => format!(
                "            pub fn {called}(&self) {{\n                self.0.happened(\"{path}.{event}\", ());\n            }}\n"
            ),
            _ => format!(
                "            pub fn {called}(&self, value: {}) {{\n                self.0.happened(\"{path}.{event}\", value);\n            }}\n",
                names.ty(ty)
            ),
        };
    }
    *out += "        }\n";
}
