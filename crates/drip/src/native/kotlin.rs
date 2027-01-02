//! The files in Kotlin. `android/plugin` has what they use.

use super::*;

const TAKEN: [&str; 32] = [
    "as",
    "break",
    "class",
    "continue",
    "do",
    "else",
    "false",
    "for",
    "fun",
    "if",
    "in",
    "interface",
    "is",
    "null",
    "object",
    "package",
    "return",
    "super",
    "this",
    "throw",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
    "while",
    // What the interfaces themselves use.
    "call",
    "app",
    "plugin",
    "drip",
];

struct Names<'n> {
    typed: &'n App,
    native: &'n Native,
    taken: BTreeSet<String>,
}

/// One function of a generated Kotlin interface.
pub struct Method {
    /// Its Kotlin name, after keywords and the names of the interface are escaped with `_`.
    pub name: String,
    /// The name of the call in Drip, for a function of the effect itself.
    pub drip: Option<String>,
    /// The names and types of its parameters, as the interface writes them.
    pub params: Vec<(String, String)>,
    /// Whether a class has to override it, or the interface already has a body.
    pub required: bool,
}

/// The methods that [`interface`] writes for one effect.
pub fn methods(typed: &App, native: &Native, code: &Code, effect: &Effect) -> Vec<Method> {
    let file = typed.decls[effect.id].file;
    let names = Names {
        typed,
        native,
        taken: taken(typed, file, code),
    };
    let mut all = vec![];
    for call in &effect.calls {
        let (name, params) = signature(&names, call);
        all.push(Method {
            name,
            drip: Some(call.name.clone()),
            params,
            required: true,
        });
    }
    if has_words(typed, effect.id) {
        let list = names.own("List", "kotlin.collections");
        let word = names.own("Word", "drip.plugin");
        all.push(Method {
            name: "words".into(),
            drip: None,
            params: vec![("words".into(), format!("{list}<{word}>"))],
            required: false,
        });
    }
    if !effect.events.is_empty() {
        let text = names.own("String", "kotlin");
        let flag = names.own("Boolean", "kotlin");
        all.push(Method {
            name: "listening".into(),
            drip: None,
            params: vec![("event".into(), text), ("yes".into(), flag)],
            required: false,
        });
    }
    all
}

/// The Kotlin name of a call and its parameters.
fn signature(names: &Names, call: &Call) -> (String, Vec<(String, String)>) {
    let kind = match call.how {
        How::Told => None,
        How::Waits => Some(names.own("Call", "drip.plugin")),
        How::Fails => Some(names.own("Tries", "drip.plugin")),
    };
    let first = kind.map(|kind| {
        (
            "call".to_string(),
            format!("{kind}<{}>", names.ty(&call.result)),
        )
    });
    let inputs = call
        .inputs
        .iter()
        .map(|(name, ty)| (free(name, &TAKEN), names.ty(ty)));
    let params: Vec<(String, String)> = first.into_iter().chain(inputs).collect();
    (free(&call.name, &TAKEN), params)
}

impl Names<'_> {
    /// `String`, or `kotlin.String` where a plugin has a `String` of its own.
    fn own(&self, name: &str, package: &str) -> String {
        if self.taken.contains(name) {
            format!("{package}.{name}")
        } else {
            name.into()
        }
    }

    fn named(&self, at: usize) -> String {
        let decl = &self.typed.decls[self.native.types[at].decl];
        format!(
            "plugin.{}.{}",
            free(&self.typed.files[decl.file].name, &TAKEN),
            decl.name
        )
    }

    fn ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Nil => self.own("Unit", "kotlin"),
            Ty::Int => self.own("Long", "kotlin"),
            Ty::Num => self.own("Double", "kotlin"),
            Ty::Bool => self.own("Boolean", "kotlin"),
            Ty::Text => self.own("String", "kotlin"),
            Ty::List(of) => format!(
                "{}<{}>",
                self.own("List", "kotlin.collections"),
                self.ty(of)
            ),
            Ty::Map(key, of) => {
                format!(
                    "{}<{}, {}>",
                    self.own("Map", "kotlin.collections"),
                    self.ty(key),
                    self.ty(of)
                )
            }
            Ty::Maybe(of) => format!("{}?", self.ty(of)),
            Ty::Error => self.own("Error", "drip.plugin"),
            Ty::Image => self.own("Image", "drip.plugin"),
            Ty::Named(at) => self.named(*at),
        }
    }

    fn kind(&self, ty: &Ty) -> String {
        let kinds = "drip.plugin.Kinds";
        match ty {
            Ty::Nil => format!("{kinds}.nil"),
            Ty::Int => format!("{kinds}.int"),
            Ty::Num => format!("{kinds}.num"),
            Ty::Bool => format!("{kinds}.bool"),
            Ty::Text => format!("{kinds}.text"),
            Ty::Error => format!("{kinds}.error"),
            Ty::Image => format!("{kinds}.image"),
            Ty::List(of) => format!("{kinds}.list({})", self.kind(of)),
            Ty::Map(key, of) => format!("{kinds}.map({}, {})", self.kind(key), self.kind(of)),
            Ty::Maybe(of) => format!("{kinds}.maybe({})", self.kind(of)),
            Ty::Named(at) => format!("{}Kind", self.named(*at)),
        }
    }
}

/// A file for each plugin that has a type, an effect or a native view.
pub fn types(typed: &App, native: &Native, code: &Code) -> Vec<(String, String)> {
    let mut files = vec![];
    for (file, group) in groups(typed, native) {
        let names = Names {
            typed,
            native,
            taken: taken(typed, file, code),
        };
        let name = &typed.files[file].name;
        let mut out = format!(
            "{FIRST}package plugin.{}\n\nimport drip.plugin.*\n",
            free(name, &TAKEN)
        );
        for at in group.types {
            named(&mut out, &names, at);
        }
        for effect in group.effects {
            interface(&mut out, &names, effect);
        }
        for view in group.views {
            shows(&mut out, &names, view);
        }
        files.push((free(name, &TAKEN), out));
    }
    files
}

fn named(out: &mut String, names: &Names, at: usize) {
    let of = &names.native.types[at];
    let name = &names.typed.decls[of.decl].name;
    let ours = |it: &str| names.own(it, "drip.plugin");
    let [kind, cases_kind, slots_name, shared] = ["Kind", "CasesKind", "Slots", "Shared"].map(ours);
    let long = names.own("Long", "kotlin");
    match &of.is {
        Is::Handle => {
            *out += &format!(
                "\n/** Something that a plugin keeps open. */\ndata class {name}(val number: {long})\n\n\
                 object {name}Kind : {kind}<{name}>(1, false) {{\n    \
                 override fun read(from: {slots_name}) = {name}(from.next() as {long})\n    \
                 override fun write(value: {name}, to: {slots_name}) = to.add(value.number)\n    \
                 override fun zeros(to: {slots_name}) = to.add(0L)\n}}\n"
            );
        }
        Is::Record(fields) => {
            let all: Vec<String> = fields
                .iter()
                .map(|(field, ty)| format!("val {}: {}", free(field, &TAKEN), names.ty(ty)))
                .collect();
            let read: Vec<String> = fields
                .iter()
                .map(|(_, ty)| format!("it.get({})", names.kind(ty)))
                .collect();
            let write: String = fields
                .iter()
                .map(|(field, ty)| {
                    format!(
                        "        it.put({}, value.{})\n",
                        names.kind(ty),
                        free(field, &TAKEN)
                    )
                })
                .collect();
            *out += &format!(
                "\ndata class {name}({})\n\nobject {name}Kind : {kind}<{name}>(1, true) {{\n    \
                 override fun read(from: {slots_name}) = from.record().let {{ {name}({}) }}\n    \
                 override fun write(value: {name}, to: {slots_name}) = to.record {{\n{write}    }}\n    \
                 override fun zeros(to: {slots_name}) = to.add(null)\n}}\n",
                all.join(", "),
                read.join(", ")
            );
        }
        Is::Enum {
            boxed,
            slots,
            cases,
        } => {
            *out += &format!("\nsealed interface {name} {{\n");
            for case in cases {
                let values: Vec<String> = names_of(case)
                    .iter()
                    .zip(&case.1)
                    .map(|(value, it)| {
                        format!("val {}: {}", free(value, &TAKEN), full(names, &it.1))
                    })
                    .collect();
                *out += &if values.is_empty() {
                    format!("    data object {} : {name}\n", case.0)
                } else {
                    format!(
                        "    data class {}({}) : {name}\n",
                        case.0,
                        values.join(", ")
                    )
                };
            }
            let zeros: Vec<&str> = slots.iter().map(|it| zero(*it)).collect();
            *out += &format!(
                "}}\n\nobject {name}Kind : {cases_kind}<{name}>({boxed}, listOf({})) {{\n",
                zeros.join(", ")
            );
            let int = names.own("Int", "kotlin");
            *out +=
                &format!("    override fun read(case: {int}, from: {shared}) = when (case) {{\n");
            for (at, case) in cases.iter().enumerate() {
                let values: Vec<String> = case
                    .1
                    .iter()
                    .map(|(_, ty, at)| format!("from.get({}{})", names.kind(ty), places(at)))
                    .collect();
                let values = if values.is_empty() {
                    String::new()
                } else {
                    format!("({})", values.join(", "))
                };
                *out += &format!("        {at} -> {name}.{}{values}\n", case.0);
            }
            *out += &format!(
                "        else -> wrong()\n    }}\n\n    override fun write(value: {name}, to: {shared}) = when (value) {{\n"
            );
            for (at, case) in cases.iter().enumerate() {
                let values: String = names_of(case)
                    .iter()
                    .zip(&case.1)
                    .map(|(value, (_, ty, at))| {
                        format!(
                            "            to.put({}, value.{}{})\n",
                            names.kind(ty),
                            free(value, &TAKEN),
                            places(at)
                        )
                    })
                    .collect();
                *out += &format!(
                    "        is {name}.{} -> {{\n            to.case({at})\n{values}        }}\n",
                    case.0
                );
            }
            *out += "    }\n}\n";
        }
    }
}

/// Inside of an `enum`, a case can be called like any type.
fn full(names: &Names, ty: &Ty) -> String {
    let all = [
        "Unit", "Long", "Double", "Boolean", "String", "List", "Map", "Error", "Image",
    ];
    let taken = all.iter().map(|it| it.to_string()).collect();
    Names { taken, ..*names }.ty(ty)
}

fn zero(of: Zero) -> &'static str {
    match of {
        Zero::Int => "0L",
        Zero::Num => "0.0",
        Zero::Bool => "false",
        Zero::Text => "\"\"",
        Zero::List => "emptyList<Any?>()",
        Zero::Map => "emptyMap<Any?, Any?>()",
        Zero::Nil => "null",
    }
}

fn interface(out: &mut String, names: &Names, effect: &Effect) {
    let name = &names.typed.decls[effect.id].name;
    *out += &format!(
        "\n/** The class that does it is called `{name}Answer`. */\ninterface {name} {{\n"
    );
    for call in &effect.calls {
        let (name, params) = signature(names, call);
        let all: Vec<String> = params
            .iter()
            .map(|(name, ty)| format!("{name}: {ty}"))
            .collect();
        *out += &format!("    fun {name}({})\n", all.join(", "));
    }
    if has_words(names.typed, effect.id) {
        let list = names.own("List", "kotlin.collections");
        let word = names.own("Word", "drip.plugin");
        *out += &format!(
            "\n    /** What the app made with the words of this plugin: at the start, and whenever there are others. On the engine's thread. */\n    \
             fun words(words: {list}<{word}>) {{}}\n"
        );
    }
    if !effect.events.is_empty() {
        let text = names.own("String", "kotlin");
        let flag = names.own("Boolean", "kotlin");
        *out += &format!(
            "\n    /** Whether any visible script listens to `event` (e.g. `{name}.{}`). On the engine's thread, on 0->1 and 1->0. */\n    \
             fun listening(event: {text}, yes: {flag}) {{}}\n",
            effect.events[0].0
        );
    }
    *out += "}\n";
    if effect.events.is_empty() {
        return;
    }
    let path = names.typed.path(effect.id);
    let app = names.own("App", "drip.plugin");
    let mut woken = String::new();
    *out += &format!(
        "\n/** What an `on {name}` in a script waits for. */\nclass {name}Events(private val app: {app}) {{\n"
    );
    for (event, ty) in &effect.events {
        let called = free(event, &TAKEN);
        *out += &match ty {
            Ty::Nil => format!(
                "    fun {called}() = app.happened(\"{path}.{event}\", drip.plugin.Kinds.nil, Unit)\n"
            ),
            _ => format!(
                "    fun {called}(value: {}) = app.happened(\"{path}.{event}\", {}, value)\n",
                names.ty(ty),
                names.kind(ty)
            ),
        };
        let (wakes, text) = (
            names.own("Wakes", "drip.plugin"),
            names.own("String", "kotlin"),
        );
        let (input, kind, value) = match ty {
            Ty::Nil => (String::new(), "drip.plugin.Kinds.nil".into(), "Unit"),
            _ => (
                format!("value: {}, ", names.ty(ty)),
                names.kind(ty),
                "value",
            ),
        };
        woken += &format!(
            "        fun {called}(wakes: {wakes}, {input}done: (why: {text}?) -> Unit) = \
             wakes.happened(\"{path}.{event}\", {kind}, {value}, done)\n"
        );
    }
    *out += &format!(
        "\n    /** For what Android woke the app for. `done` hears when all that the app does about it is over. */\n    companion object {{\n{woken}    }}\n"
    );
    *out += "}\n";
}

fn shows(out: &mut String, names: &Names, view: &View) {
    let name = &view.name;
    let ty = |input: &Input| match input {
        Input::Value(ty) => names.ty(ty),
        Input::Does(takes) => {
            let takes: Vec<String> = takes.iter().map(|ty| names.ty(ty)).collect();
            format!("({}) -> {}", takes.join(", "), names.ty(&Ty::Nil))
        }
    };
    let inputs = view.inputs.iter();
    let inputs: Vec<String> = inputs
        .map(|(name, input)| format!("{}: {}", free(name, &TAKEN), ty(input)))
        .collect();
    let around = if view.holds { "PhoneBox" } else { "PhoneView" };
    let around = names.own(around, "drip.plugin");
    *out += &format!(
        "\n/** The class of the view is called `{name}`. */\ninterface {name}View : {around}"
    );
    if !inputs.is_empty() {
        *out += &format!(
            " {{\n    /** What a script gives it: once, and again each time that something in it is another one. */\n    fun show({})\n}}",
            inputs.join(", ")
        );
    }
    *out += "\n";
}

/// Who does which effect, and which class is which view.
pub fn plugins(
    typed: &App,
    native: &Native,
    code: &Code,
    mark: &str,
    android: Option<&crate::needs::Android>,
) -> String {
    let names = Names {
        typed,
        native,
        taken: BTreeSet::new(),
    };
    let package = |file: usize| format!("plugin.{}", free(&typed.files[file].name, &TAKEN));
    let list = |all: &[String]| {
        let all: Vec<String> = all
            .iter()
            .map(|it| format!("\"{}\"", it.replace('$', "\\$")))
            .collect();
        format!("listOf({})", all.join(", "))
    };
    // What the app allows is here and not in a module, so an update can't change it.
    let android = android.map_or(String::new(), |it| {
        let (always, never) = (list(&it.names.always), list(&it.names.never));
        format!(", AndroidNames({}, {always}, {never})", list(&it.allowed))
    });
    let mut out = format!(
        "{FIRST}package drip.app\n\nimport drip.plugin.*\n\n/** The plugins in Kotlin of this app. */\n\
         class Plugins(app: App) : drip.plugin.Plugins(app{android}) {{\n    override val made = \"{mark}\"\n\n"
    );
    for (at, effect) in native.effects.iter().enumerate() {
        let name = &typed.decls[effect.id].name;
        out += &format!(
            "    private val answer{at} by lazy {{ {}.{name}Answer(app) }}\n",
            package(code.kotlin[&effect.id])
        );
    }
    let early = native.effects.iter().enumerate();
    let early = early.filter(|(_, effect)| is_early(typed, effect, code));
    let early: String = early
        .map(|(at, effect)| {
            let name = &typed.decls[effect.id].name;
            format!("        told(\"{name}\") {{ answer{at} }}\n")
        })
        .collect();
    if !early.is_empty() {
        out += &format!("\n    override fun begins() {{\n{early}    }}\n");
    }
    let words = native.effects.iter().enumerate();
    let words = words.filter(|(_, effect)| has_words(typed, effect.id));
    let words: String = words
        .map(|(at, effect)| {
            let decl = &typed.decls[effect.id];
            let (name, plugin) = (&decl.name, &typed.files[decl.file].name);
            format!("        told(\"{name}\") {{ answer{at}.words(words.filter {{ it.word.startsWith(\"{plugin}.\") }}) }}\n")
        })
        .collect();
    if !words.is_empty() {
        out += &format!("\n    override fun words(words: List<Word>) {{\n{words}    }}\n");
    }
    let mut listened = String::new();
    for (at, effect) in native.effects.iter().enumerate() {
        if effect.events.is_empty() {
            continue;
        }
        let name = &typed.decls[effect.id].name;
        let path = typed.path(effect.id);
        for (event, _) in &effect.events {
            let full = format!("{path}.{event}");
            let qualified = format!("{name}.{event}");
            listened += &format!(
                "            \"{full}\" -> told(\"{qualified}\") {{ answer{at}.listening(\"{qualified}\", yes) }}\n"
            );
        }
    }
    if !listened.is_empty() {
        out += &format!(
            "\n    override fun listening(event: String, yes: Boolean) {{\n        when (event) {{\n{listened}        }}\n    }}\n"
        );
    }
    out += "\n    override fun asked(call: Long, effect: String, inputs: Slots): Boolean {\n        when (effect.substringBefore(' ')) {\n";
    for (at, effect) in native.effects.iter().enumerate() {
        for call in &effect.calls {
            let path = format!("{}.{}", typed.path(effect.id), call.name);
            let mut inputs: Vec<String> = call
                .inputs
                .iter()
                .map(|(_, ty)| format!("inputs.get({})", names.kind(ty)))
                .collect();
            let (start, end) = match call.how {
                How::Told => ("told(effect) {".to_string(), "}"),
                How::Waits | How::Fails => {
                    inputs.insert(0, "it".into());
                    let how = if call.how == How::Fails {
                        "tries"
                    } else {
                        "waits"
                    };
                    (
                        format!(
                            "{how}(call, effect, {}, {}) {{",
                            call.opens,
                            names.kind(&call.result)
                        ),
                        "}",
                    )
                }
            };
            out += &format!(
                "            \"{path}\" -> {start} answer{at}.{}({}) {end}\n",
                free(&call.name, &TAKEN),
                inputs.join(", ")
            );
        }
    }
    out += "            else -> return false\n        }\n        return true\n    }\n\n";
    out += "    override val views: Map<String, (App, Caller) -> Shown> = mapOf(\n";
    for view in &native.views {
        let name = format!("{}.{}", typed.files[view.file].name, view.name);
        let made = format!("{}.{}(app)", package(view.file), view.name);
        let inputs: Vec<String> = view.inputs.iter().map(|it| given(&names, &it.1)).collect();
        let content = if view.holds { ", made::content" } else { "" };
        let show = if inputs.is_empty() {
            String::new()
        } else {
            format!("made.show({}) ", inputs.join(", "))
        };
        out += &format!(
            "        \"{name}\" to {{ app, {} -> {made}.let {{ made -> Shown(made{content}) {{ {show}}} }} }},\n",
            if show.contains("call(") { "call" } else { "_" }
        );
    }
    out + "    )\n}\n"
}

/// An input of a native view, out of the slots `it`.
fn given(names: &Names, input: &Input) -> String {
    let takes = match input {
        Input::Value(ty) => return format!("it.get({})", names.kind(ty)),
        Input::Does(takes) => takes,
    };
    let (mut inputs, mut puts) = (vec![], String::new());
    for (at, ty) in takes.iter().enumerate() {
        inputs.push(format!("v{at}: {}", names.ty(ty)));
        puts += &format!(".item({}, v{at})", names.kind(ty));
    }
    format!(
        "it.function().let {{ f -> {{ {} -> call(f, Slots(){puts}) }} }}",
        inputs.join(", ")
    )
}
