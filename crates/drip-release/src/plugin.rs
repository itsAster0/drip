//! Reads `plugin.drip`, where a plugin says what its native half needs from the phone:
//!
//! ```text
//! android {
//!   permission: "android.permission.CAMERA" for Camera.photo, Camera.scan
//!   permission: "android.permission.WRITE_EXTERNAL_STORAGE" up_to 28 for Files.save
//!   min: 24
//! }
//! ```

use std::collections::BTreeSet;

/// What `targets` in the block `android` can name.
const ANDROID_TARGETS: &[&str] = &["android-arm64", "android-arm32", "android-x86"];

/// What the native half of a plugin needs. Without the file, it needs nothing.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Plugin {
    pub permissions: Vec<Permission>,
    /// The oldest version of Android that it runs on.
    pub oldest: Option<u32>,
    /// The targets that it runs on. None means all.
    pub targets: Option<Vec<String>>,
    /// Whether the plugin is made in `Plugins.begins()`, before `main`.
    pub early: bool,
    /// For a plugin that lets scripts name what they want of Android.
    pub names: Option<Names>,
}

/// What a script may name of Android: packages such as `android.webkit`, and classes such as `android.content.Intent`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Names {
    /// The setting of the plugin that has the list of the app.
    pub setting: String,
    pub always: Vec<String>,
    /// These lead around the list, so nothing allows them.
    pub never: Vec<String>,
    /// Classes for which the plugin itself has a real one that a script fills in, such as `android.webkit.WebViewClient`.
    pub extends: Vec<String>,
}

/// Whether this package or class has this class in it, or is it.
pub fn holds(entry: &str, class: &str) -> bool {
    let rest = class.strip_prefix(entry);
    rest.is_some_and(|it| it.is_empty() || it.starts_with(['.', '$']))
}

/// These without the ones that another one has in it.
pub fn outermost(all: &BTreeSet<String>) -> Vec<&str> {
    let inside = |it: &String| all.iter().any(|other| other != it && holds(other, it));
    let left = all.iter().filter(|it| !inside(it));
    left.map(String::as_str).collect()
}

/// The class in a text that names something of Android, as `android.webkit.WebView.reload()` does.
pub fn class_in(text: &str) -> Option<&str> {
    let path = text.split('(').next().unwrap_or("");
    let good = |it: char| it.is_ascii_alphanumeric() || matches!(it, '.' | '_' | '$' | '=' | '@');
    if !ROOTS.iter().any(|root| path.starts_with(root)) || !path.chars().all(good) {
        return None;
    }
    let mut end = 0;
    for part in path.split('.') {
        end += part.len();
        if part.starts_with(|it: char| it.is_ascii_uppercase()) {
            // `android.intent.action.VIEW` is a word for Android, and no class.
            let word = part.len() > 1 && !part.contains(|it: char| it.is_ascii_lowercase());
            let whole = end == text.len() && !path.starts_with("java");
            return (!(word && whole)).then_some(&path[..end]);
        }
        end += 1;
    }
    None
}

const ROOTS: [&str; 6] = ["android.", "java.", "javax.", "org.", "dalvik.", "com."];

impl Plugin {
    pub fn runs_on(&self, target: &str) -> bool {
        let all = self.targets.as_ref();
        all.is_none_or(|all| all.iter().any(|it| it == target))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Permission {
    pub name: String,
    /// The last version of Android on which it's needed. Newer ones do the same without it.
    pub up_to: Option<u32>,
    /// What asks for it: `Camera.scan`, or `Camera` for all of it.
    pub uses: Vec<String>,
    pub line: usize,
}

impl Permission {
    /// As the list of a build and [`crate::Manifest`] have it.
    pub fn listed(&self) -> String {
        listed(&self.name, self.up_to)
    }
}

const UP_TO: &str = " up_to ";

/// One that ends with a version is another one than that without an end, because an app can't count on it everywhere.
pub(crate) fn listed(name: &str, up_to: Option<u32>) -> String {
    up_to.map_or(name.into(), |newest| format!("{name}{UP_TO}{newest}"))
}

/// The name, and the last version of Android with it.
pub(crate) fn unlisted(permission: &str) -> (&str, Option<u32>) {
    match permission.split_once(UP_TO) {
        Some((name, newest)) => (name, newest.parse().ok()),
        None => (permission, None),
    }
}

/// The permissions that Android asks the user about. It gives all others when the app is installed. One that isn't here fails in the
/// plugin, as `.Denied` or however that says it.
const ASKED: &[&str] = &[
    "ACCEPT_HANDOVER",
    "ACCESS_BACKGROUND_LOCATION",
    "ACCESS_COARSE_LOCATION",
    "ACCESS_FINE_LOCATION",
    "ACCESS_LOCAL_NETWORK",
    "ACCESS_MEDIA_LOCATION",
    "ACTIVITY_RECOGNITION",
    "ANSWER_PHONE_CALLS",
    "BLUETOOTH_ADVERTISE",
    "BLUETOOTH_CONNECT",
    "BLUETOOTH_SCAN",
    "BODY_SENSORS",
    "BODY_SENSORS_BACKGROUND",
    "CALL_PHONE",
    "CAMERA",
    "GET_ACCOUNTS",
    "NEARBY_WIFI_DEVICES",
    "POST_NOTIFICATIONS",
    "PROCESS_OUTGOING_CALLS",
    "READ_CALENDAR",
    "READ_CALL_LOG",
    "READ_CONTACTS",
    "READ_EXTERNAL_STORAGE",
    "READ_MEDIA_AUDIO",
    "READ_MEDIA_IMAGES",
    "READ_MEDIA_VIDEO",
    "READ_MEDIA_VISUAL_USER_SELECTED",
    "READ_PHONE_NUMBERS",
    "READ_PHONE_STATE",
    "READ_SMS",
    "RECEIVE_MMS",
    "RECEIVE_SMS",
    "RECEIVE_WAP_PUSH",
    "RECORD_AUDIO",
    "SEND_SMS",
    "UWB_RANGING",
    "WRITE_CALENDAR",
    "WRITE_CALL_LOG",
    "WRITE_CONTACTS",
    "WRITE_EXTERNAL_STORAGE",
];

/// Whether the user has to say yes to this permission while the app runs.
pub fn asks_user(permission: &str) -> bool {
    let name = permission.strip_prefix("android.permission.");
    name.is_some_and(|name| ASKED.contains(&name))
}

const FORM: &str = "it's one of `permission: \"android.permission.CAMERA\" for Camera.scan`, with `up_to 28` before `for` when newer versions of Android \
     don't want it, `min: 24`, `targets: android-arm64, android-x86`, `early: true`, and for a plugin that uses Android by names `names: allow`, `always: java.util`, `never: java.lang.Class` and `extends: android.webkit.WebViewClient`";

impl Plugin {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut plugin = Plugin::default();
        let mut early = None;
        let mut names = None;
        let (mut always, mut never, mut extends) = (vec![], vec![], vec![]);
        // Whether the block is still to come, open or over.
        let mut block = 0;
        for (at, line) in text.lines().enumerate() {
            let wrong = |why: &str| Err(format!("line {}: {why}", at + 1));
            // No name has two of them, so a comment can start anywhere.
            let line = line.split("//").next().unwrap_or("").trim();
            match (line, block) {
                ("", _) => {}
                ("android {", 0) | ("}", 1) => block += 1,
                (_, 1) => {
                    let Some((key, value)) = line.split_once(':') else {
                        return wrong(FORM);
                    };
                    match (key.trim(), value.trim()) {
                        ("permission", value) => match permission(value, at + 1) {
                            Some(permission) => plugin.permissions.push(permission),
                            None => return wrong(FORM),
                        },
                        ("min", value) if plugin.oldest.is_none() => match value.parse() {
                            Ok(oldest) => plugin.oldest = Some(oldest),
                            Err(_) => return wrong(FORM),
                        },
                        ("min", _) => return wrong("`min` is there twice"),
                        ("targets", value) if plugin.targets.is_none() => match targets(value) {
                            Ok(all) => plugin.targets = Some(all),
                            Err(why) => return wrong(&why),
                        },
                        ("targets", _) => return wrong("`targets` is there twice"),
                        ("early", "true") if early.is_none() => early = Some(true),
                        ("early", "false") if early.is_none() => early = Some(false),
                        ("early", _) if early.is_some() => return wrong("`early` is there twice"),
                        ("names", value) if names.is_none() => names = Some(value.to_string()),
                        ("names", _) => return wrong("`names` is there twice"),
                        (key @ ("always" | "never" | "extends"), value) => {
                            let all = value.split(',').map(|it| it.trim().to_string());
                            let all: Vec<String> = all.collect();
                            if all.iter().any(|it| {
                                !it.contains('.')
                                    || !it
                                        .chars()
                                        .all(|it| it.is_ascii_alphanumeric() || ".$_".contains(it))
                            }) {
                                return wrong(FORM);
                            }
                            match key {
                                "always" => always.extend(all),
                                "never" => never.extend(all),
                                _ => extends.extend(all),
                            }
                        }
                        _ => return wrong(FORM),
                    }
                }
                _ => return wrong("only one `android { }` stands here"),
            }
        }
        if block == 1 {
            return Err("`android {` doesn't end".into());
        }
        plugin.early = early.unwrap_or(false);
        plugin.names = names.map(|setting| Names {
            setting,
            always,
            never,
            extends,
        });
        Ok(plugin)
    }
}

fn targets(value: &str) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = vec![];
    for name in value.split(',').map(str::trim) {
        if name.is_empty() {
            return Err(FORM.into());
        }
        if !ANDROID_TARGETS.contains(&name) {
            let known = ANDROID_TARGETS.join(", ");
            return Err(format!("`{name}` isn't one of {known}"));
        }
        if all.iter().any(|it| it == name) {
            return Err(format!("`{name}` is there twice"));
        }
        all.push(name.into());
    }
    Ok(all)
}

fn permission(value: &str, line: usize) -> Option<Permission> {
    let (name, uses) = value.strip_prefix('"')?.split_once('"')?;
    let mut uses = uses.trim();
    let mut up_to = None;
    if let Some(rest) = uses.strip_prefix("up_to ") {
        let (newest, rest) = rest.trim().split_once(' ')?;
        up_to = Some(newest.parse().ok()?);
        uses = rest.trim();
    }
    let uses = uses.strip_prefix("for ")?;
    let uses: Vec<String> = uses.split(',').map(|it| it.trim().to_string()).collect();
    let good = |text: &str| {
        let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
        !text.is_empty() && text.chars().all(good)
    };
    let all = good(name) && uses.iter().all(|it| good(it));
    all.then(|| Permission {
        name: name.into(),
        up_to,
        uses,
        line,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_asks_for_a_permission() {
        let text = "// The camera\nandroid {\n  permission: \"android.permission.CAMERA\" for Camera.photo, Camera.scan // both\n\n  \
                    permission: \"x.Y\" for Camera\n  min: 24\n}\n";
        let permission = |name: &str, uses: &[&str], line| Permission {
            name: name.into(),
            up_to: None,
            uses: uses.iter().map(|it| it.to_string()).collect(),
            line,
        };
        let want = Plugin {
            permissions: vec![
                permission(
                    "android.permission.CAMERA",
                    &["Camera.photo", "Camera.scan"],
                    3,
                ),
                permission("x.Y", &["Camera"], 5),
            ],
            oldest: Some(24),
            targets: None,
            early: false,
            names: None,
        };
        assert_eq!(Plugin::read(text), Ok(want));
        assert_eq!(Plugin::read(""), Ok(Plugin::default()));
        assert!(Plugin::read("android {\n  early: true\n}\n").unwrap().early);
        let names = "android {\n  names: allow\n  always: java.util, java.lang.Math\n  always: java.text\n  never: dalvik.system\n  extends: a.B$C, a.D\n}\n";
        assert_eq!(
            Plugin::read(names).unwrap().names,
            Some(Names {
                setting: "allow".into(),
                always: ["java.util", "java.lang.Math", "java.text"]
                    .map(String::from)
                    .into(),
                never: vec!["dalvik.system".into()],
                extends: vec!["a.B$C".into(), "a.D".into()],
            })
        );
        assert!(Plugin::read("android {\n  names: allow\n  never: a b\n}\n").is_err());
        assert!(
            !Plugin::read("android {\n  early: false\n}\n")
                .unwrap()
                .early
        );
        let limited =
            Plugin::read("android {\n  targets: android-arm64, android-x86\n}\n").unwrap();
        assert!(limited.runs_on("android-arm64"));
        assert!(!limited.runs_on("android-arm32"));
        assert!(limited.runs_on("android-x86"));
        assert!(!limited.runs_on("ios"));
        assert!(Plugin::default().runs_on("android-arm32"));
        let old = Plugin::read("android {\n  permission: \"x.Y\" up_to 28 for Files.save\n}");
        let old = old.unwrap().permissions.remove(0);
        assert_eq!((&*old.name, old.up_to), ("x.Y", Some(28)));
        assert_eq!(old.listed(), "x.Y up_to 28");
    }

    #[test]
    fn a_name_of_android_has_its_class_in_it() {
        let class = |text| class_in(text);
        assert_eq!(
            class("android.webkit.WebView.loadUrl(java.lang.String)"),
            Some("android.webkit.WebView")
        );
        assert_eq!(
            class("android.os.Build$VERSION.SDK_INT"),
            Some("android.os.Build$VERSION")
        );
        assert_eq!(
            class("android.graphics.Rect.left="),
            Some("android.graphics.Rect")
        );
        assert_eq!(class("java.lang.String"), Some("java.lang.String"));
        assert_eq!(class("java.net.URL"), Some("java.net.URL"));
        assert_eq!(class("android.R.id"), Some("android.R"));
        assert_eq!(class("android.intent.action.VIEW"), None);
        assert_eq!(class("android.permission.POST_NOTIFICATIONS"), None);
        assert_eq!(class("android.webkit."), None);
        assert_eq!(class("java.util is a package. Yes"), None);
        assert_eq!(class("The end"), None);
        assert!(holds("android.webkit", "android.webkit.WebView"));
        assert!(holds("android.os.Build", "android.os.Build$VERSION"));
        assert!(!holds("android.web", "android.webkit.WebView"));
        assert!(!holds("java.lang.Class", "java.lang.ClassLoader"));
    }

    #[test]
    fn a_mistake_names_its_line() {
        let wrong = |line: &str| Plugin::read(&format!("android {{\n{line}\n}}")).unwrap_err();
        for line in [
            "permission: CAMERA for Camera",
            "permission: \"CAMERA\"",
            "permission: \"CAMERA\" for",
            "permission: \"CAMERA\" for Camera,",
            "permission: \"a b\" for Camera",
            "permission: \"CAMERA\" up_to for Camera",
            "permission: \"CAMERA\" up_to new for Camera",
            "permission: \"CAMERA\" up_to 28",
            "permissions: \"CAMERA\" for Camera",
            "min: old",
            "min 24",
            "targets:",
            "targets: android-arm64,",
            "early: yes",
        ] {
            assert_eq!(wrong(line), format!("line 2: {FORM}"), "{line}");
        }
        assert_eq!(
            wrong("early: true\nearly: false"),
            "line 3: `early` is there twice"
        );
        assert_eq!(wrong("min: 2\nmin: 3"), "line 3: `min` is there twice");
        assert_eq!(
            wrong("targets: android-arm64\ntargets: android-x86"),
            "line 3: `targets` is there twice"
        );
        assert_eq!(
            wrong("targets: android-arm64, android-arm64"),
            "line 2: `android-arm64` is there twice"
        );
        assert_eq!(
            wrong("targets: ios"),
            "line 2: `ios` isn't one of android-arm64, android-arm32, android-x86"
        );
        assert_eq!(wrong("}"), "line 3: only one `android { }` stands here");
        assert!(Plugin::read("android {").is_err());
        assert!(Plugin::read("min: 24").is_err());
    }
}
