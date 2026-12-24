//! Reads `plugin.drip`, where a plugin says what its native half needs from the phone:
//!
//! ```text
//! android {
//!   permission: "android.permission.CAMERA" for Camera.photo, Camera.scan
//!   min: 24
//! }
//! ```

/// What the native half of a plugin needs. Without the file, it needs nothing.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Plugin {
    pub permissions: Vec<Permission>,
    /// The oldest version of Android that it runs on.
    pub oldest: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Permission {
    pub name: String,
    /// What asks for it: `Camera.scan`, or `Camera` for all of it.
    pub uses: Vec<String>,
    pub line: usize,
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

const FORM: &str =
    "it's one of `permission: \"android.permission.CAMERA\" for Camera.scan` and `min: 24`";

impl Plugin {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut plugin = Plugin::default();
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
                        _ => return wrong(FORM),
                    }
                }
                _ => return wrong("only one `android { }` stands here"),
            }
        }
        if block == 1 {
            return Err("`android {` doesn't end".into());
        }
        Ok(plugin)
    }
}

fn permission(value: &str, line: usize) -> Option<Permission> {
    let (name, uses) = value.strip_prefix('"')?.split_once('"')?;
    let uses = uses.trim().strip_prefix("for ")?;
    let uses: Vec<String> = uses.split(',').map(|it| it.trim().to_string()).collect();
    let good = |text: &str| {
        let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
        !text.is_empty() && text.chars().all(good)
    };
    let all = good(name) && uses.iter().all(|it| good(it));
    all.then(|| Permission {
        name: name.into(),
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
        };
        assert_eq!(Plugin::read(text), Ok(want));
        assert_eq!(Plugin::read(""), Ok(Plugin::default()));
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
            "permissions: \"CAMERA\" for Camera",
            "min: old",
            "min 24",
        ] {
            assert_eq!(wrong(line), format!("line 2: {FORM}"), "{line}");
        }
        assert_eq!(wrong("min: 2\nmin: 3"), "line 3: `min` is there twice");
        assert_eq!(wrong("}"), "line 3: only one `android { }` stands here");
        assert!(Plugin::read("android {").is_err());
        assert!(Plugin::read("min: 24").is_err());
    }
}
