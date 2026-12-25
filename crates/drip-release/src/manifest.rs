//! Reads the finished `AndroidManifest.xml`, the one that Android made out of the app's own and those of all libraries. It's an
//! ordinary text there. Only the few things that a release has to know are kept.

use crate::plugin::{listed, unlisted};
use std::collections::{BTreeMap, BTreeSet};

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Manifest {
    /// `package`, which is the app's id.
    pub app: String,
    /// The oldest version of Android that it runs on, as a number such as 26.
    pub oldest: u32,
    pub permissions: BTreeSet<String>,
    /// Permissions that the app itself brings, so that others can ask for them. Libraries do this for their own use.
    pub own: BTreeSet<String>,
    /// The classes that Android itself starts, such as those of a `service`.
    pub parts: BTreeSet<String>,
}

impl Manifest {
    /// Whether the app has this permission on each phone where something needs it. One that ends with a version is good for one that ends earlier.
    pub fn has(&self, permission: &str) -> bool {
        self.permissions.iter().any(|it| covers(it, permission))
    }
}

/// Whether the first permission is there wherever the second is needed.
pub fn covers(has: &str, needs: &str) -> bool {
    let ((name, newest), (needed, up_to)) = (unlisted(has), unlisted(needs));
    name == needed && newest.is_none_or(|newest| up_to.is_some_and(|it| it <= newest))
}

const PARTS: &[&str] = &["activity", "service", "receiver", "provider"];

/// The line that asks for a permission.
pub fn line_for(permission: &str) -> String {
    let (name, up_to) = unlisted(permission);
    let end = up_to.map_or(String::new(), |it| {
        format!(" android:maxSdkVersion=\"{it}\"")
    });
    format!("<uses-permission android:name=\"{name}\"{end} />")
}

impl Manifest {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        Self::read_as(bytes, false)
    }

    /// The one of a plugin, which goes into that of the app, so it has no `package`.
    pub fn read_library(bytes: &[u8]) -> Result<Self, String> {
        Self::read_as(bytes, true)
    }

    fn read_as(bytes: &[u8], library: bool) -> Result<Self, String> {
        // The start of the form that Android packs into an app.
        if bytes.starts_with(&[3, 0, 8, 0]) {
            return Err(
                "this is the packed one out of an app. The build of the app has the same as a text"
                    .into(),
            );
        }
        let text = str::from_utf8(bytes).map_err(|_| "it isn't UTF-8")?;
        let mut reader = Reader {
            all: text,
            rest: text.strip_prefix('\u{feff}').unwrap_or(text),
            library,
        };
        let mut manifest = Manifest {
            oldest: 1,
            ..Manifest::default()
        };
        reader.read(&mut manifest).map_err(|why| {
            let line = text[..text.len() - reader.rest.len()].matches('\n').count() + 1;
            format!("line {line}: {why}")
        })?;
        Ok(manifest)
    }

    fn take(
        &mut self,
        tag: &str,
        depth: usize,
        value: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let name = || {
            let name = value.get("android:name").cloned();
            name.ok_or(format!("`{tag}` has no `android:name`"))
        };
        if depth == 2 {
            if PARTS.contains(&tag) {
                self.parts.insert(name()?);
            }
            return Ok(());
        }
        match tag {
            "uses-permission" | "uses-permission-sdk-23" => {
                // Newer versions of Android don't give one with `maxSdkVersion`, so its name alone would say too much.
                let newest = value.get("android:maxSdkVersion").map(|newest| {
                    let number = newest.parse();
                    number.map_err(|_| format!("`{newest}` isn't a version"))
                });
                self.permissions
                    .insert(listed(&name()?, newest.transpose()?));
            }
            "permission" => _ = self.own.insert(name()?),
            "uses-sdk" => {
                if let Some(oldest) = value.get("android:minSdkVersion") {
                    let number = oldest.parse();
                    self.oldest = number.map_err(|_| format!("`{oldest}` isn't a version"))?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

struct Reader<'a> {
    all: &'a str,
    rest: &'a str,
    library: bool,
}

impl<'a> Reader<'a> {
    fn read(&mut self, manifest: &mut Manifest) -> Result<(), String> {
        let mut open: Vec<&str> = vec![];
        let mut short = String::new();
        let mut there = false;
        loop {
            let text = self.until("<");
            if text.is_none() || open.is_empty() {
                let text = text.unwrap_or(self.rest);
                if !text.trim().is_empty() {
                    return Err("there is text outside of `<manifest>`".into());
                }
            }
            if text.is_none() {
                break;
            }
            if self.skip("!--") {
                self.until("-->").ok_or("a comment doesn't end")?;
            } else if self.skip("![CDATA[") {
                self.until("]]>").ok_or("a `CDATA` doesn't end")?;
            } else if self.skip("?") {
                self.until("?>").ok_or("a `<?` doesn't end")?;
            } else if self.skip("!") {
                // It could give names another meaning.
                return Err("a manifest has no `<!`".into());
            } else if self.skip("/") {
                let name = self.name()?;
                self.space();
                if open.pop() != Some(name) || !self.skip(">") {
                    return Err(format!("`</{name}>` ends nothing"));
                }
            } else {
                let tag = self.name()?;
                let (values, ended) = self.values(tag)?;
                match open.as_slice() {
                    [] if tag != "manifest" || there => {
                        return Err(format!("`{tag}` stands where only one `manifest` can"));
                    }
                    [] => {
                        there = true;
                        let prefix = values.iter().find(|(_, value)| *value == ANDROID);
                        let prefix = prefix.and_then(|(name, _)| name.strip_prefix("xmlns:"));
                        short = prefix.unwrap_or("android").into();
                        let app = values.get("package").cloned();
                        let app = app.or(self.library.then(String::new));
                        manifest.app = app.ok_or("`manifest` has no `package`")?;
                    }
                    [_] | [_, "application"] => {
                        // Nearly always it's `android` already.
                        let values = values.into_iter().map(|(name, value)| {
                            let name = match name.split_once(':') {
                                Some((prefix, name)) if prefix == short => {
                                    format!("android:{name}")
                                }
                                Some((_, name)) => format!("other:{name}"),
                                None => name,
                            };
                            (name, value)
                        });
                        manifest.take(tag, open.len(), &values.collect())?;
                    }
                    _ => {}
                }
                if !ended {
                    open.push(tag);
                }
            }
        }
        match open.last() {
            Some(tag) => Err(format!("`<{tag}>` doesn't end")),
            None if !there => Err("there is no `<manifest>`".into()),
            None => Ok(()),
        }
    }

    /// The values of a tag, and whether it ends right there.
    fn values(&mut self, tag: &str) -> Result<(BTreeMap<String, String>, bool), String> {
        let mut values = BTreeMap::new();
        loop {
            let space = self.space();
            if self.skip("/>") {
                return Ok((values, true));
            }
            if self.skip(">") {
                return Ok((values, false));
            }
            if !space {
                return Err(format!("`<{tag}` can't be read"));
            }
            let name = self.name()?;
            self.space();
            if !self.skip("=") {
                return Err(format!("`{name}` has no value"));
            }
            self.space();
            let quote = match self.rest.chars().next() {
                Some(quote @ ('"' | '\'')) => quote,
                _ => return Err(format!("the value of `{name}` has no quotes")),
            };
            self.rest = &self.rest[1..];
            let end = if quote == '"' { "\"" } else { "'" };
            let value = self.until(end);
            let value = value.ok_or(format!("the value of `{name}` doesn't end"))?;
            if values.insert(name.into(), plain(value)?).is_some() {
                return Err(format!("`{name}` is there twice"));
            }
        }
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let good = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':');
        let end = self.rest.find(|c| !good(c)).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        if name.is_empty() {
            return Err("a name is missing".into());
        }
        self.rest = rest;
        Ok(name)
    }

    fn skip(&mut self, text: &str) -> bool {
        let rest = self.rest.strip_prefix(text);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn space(&mut self) -> bool {
        let before = self.rest.len();
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        self.rest.len() < before
    }

    /// What comes before `end`, which is left out. Without one, nothing moves.
    fn until(&mut self, end: &str) -> Option<&'a str> {
        debug_assert!(self.all.ends_with(self.rest));
        let (before, rest) = self.rest.split_once(end)?;
        self.rest = rest;
        Some(before)
    }
}

/// A value with its `&amp;` and the like written out.
fn plain(value: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut parts = value.split('&');
    out += parts.next().unwrap_or("");
    for part in parts {
        let (name, rest) = part.split_once(';').ok_or("an `&` has no `;` after it")?;
        let number = name.strip_prefix('#').and_then(|number| {
            let code = match number.strip_prefix('x') {
                Some(number) => u32::from_str_radix(number, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        });
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => number.ok_or(format!("`&{name};` is unknown"))?,
        });
        out += rest;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MERGED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!-- <uses-permission android:name="commented.OUT" /> -->
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="in.vitap.mate" android:versionCode="41">

    <uses-sdk android:minSdkVersion="26" android:targetSdkVersion="37" />

    <uses-permission android:name="android.permission.INTERNET" />
    <uses-permission
        android:name='android.permission.CAMERA'
        android:usesPermissionFlags="neverForLocation" ></uses-permission>
    <uses-permission-sdk-23 android:name="a.&#x42;&#67;&amp;" />
    <permission
        android:name="in.vitap.mate.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"
        android:protectionLevel="signature" />
    <uses-feature android:name="android.hardware.camera" android:required="false" />
    <application android:label="Mate &lt;3">
        <meta-data android:name="x" android:value=">" />
        <receiver android:name="plugin.background_android.Moments" android:exported="false">
            <meta-data android:name="too.DEEP" />
        </receiver>
        <!-- Not a permission of the app. -->
        <uses-permission android:name="too.DEEP" />
        <![CDATA[ <uses-permission android:name="only.TEXT" /> ]]>
    </application>
</manifest>
"#;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_merged_manifest_says_what_the_app_may_do() {
        let want = Manifest {
            app: "in.vitap.mate".into(),
            oldest: 26,
            permissions: set(&[
                "android.permission.CAMERA",
                "android.permission.INTERNET",
                "a.BC&",
            ]),
            own: set(&["in.vitap.mate.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"]),
            parts: set(&["plugin.background_android.Moments"]),
        };
        assert_eq!(Manifest::read(MERGED.as_bytes()), Ok(want.clone()));
        let windows = format!("\u{feff}{}", MERGED.replace('\n', "\r\n"));
        assert_eq!(Manifest::read(windows.as_bytes()), Ok(want.clone()));
        // The short name for Android is up to whoever writes it.
        let other = MERGED
            .replace("android:", "a:")
            .replace("xmlns:android", "xmlns:a");
        assert_eq!(Manifest::read(other.as_bytes()), Ok(want));
        let foreign = MERGED.replace("android:minSdkVersion", "tools:minSdkVersion");
        assert_eq!(Manifest::read(foreign.as_bytes()).unwrap().oldest, 1);
        let library =
            "<manifest><application><service android:name='a.B' /></application></manifest>";
        assert!(Manifest::read(library.as_bytes()).is_err());
        let library = Manifest::read_library(library.as_bytes()).unwrap();
        assert_eq!(library.parts, set(&["a.B"]));
        let demo = include_bytes!("../../../android/demo/AndroidManifest.xml");
        assert_eq!(Manifest::read(demo).unwrap().app, "drip.demo");
    }

    #[test]
    fn a_wrong_manifest_names_its_line() {
        let wrong = |text: &str| Manifest::read(text.as_bytes()).unwrap_err();
        let twice = MERGED.replace("android:name=\"a.", "android:name=\"b\" android:name=\"a.");
        assert_eq!(wrong(&twice), "line 12: `android:name` is there twice");
        let unnamed = MERGED.replace(
            "<permission\n        android:name",
            "<permission\n        android:nam",
        );
        assert_eq!(
            wrong(&unnamed),
            "line 15: `permission` has no `android:name`"
        );
        assert_eq!(
            wrong("<manifest package='a'>"),
            "line 1: `<manifest>` doesn't end"
        );
        assert_eq!(wrong("<manifest/>"), "line 1: `manifest` has no `package`");
        assert_eq!(wrong(""), "line 1: there is no `<manifest>`");
        for bad in [
            "<!DOCTYPE x [<!ENTITY a 'b'>]><manifest package='a'/>",
            "<manifest package='a'/><manifest package='b'/>",
            "<manifest package='a'/>x",
            "<manifest package='a'></application>",
            "<manifest package='&b;'/>",
            "<manifest package='a' b/>",
            "<manifest package=a/>",
            "<manifest package='a'><uses-permission/></manifest>",
            "<manifest package='a'><uses-sdk android:minSdkVersion='x'/></manifest>",
            "<application/>",
        ] {
            wrong(bad);
        }
        assert!(
            Manifest::read(&[3, 0, 8, 0, 1])
                .unwrap_err()
                .contains("packed")
        );
    }

    #[test]
    fn a_permission_can_end_with_a_version_of_android() {
        let xml = r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="a.b">
            <uses-sdk android:minSdkVersion="26" android:targetSdkVersion="36" />
            <uses-permission android:name="android.permission.INTERNET" />
            <uses-permission android:name="android.permission.WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="28" />
            <uses-permission-sdk-23 android:name="android.permission.BLUETOOTH" android:maxSdkVersion="30" />
            <uses-permission android:name="android.permission.CAMERA" android:maxSdkVersion="28" />
            <uses-permission android:name="android.permission.CAMERA" />
        </manifest>"#;
        let read = Manifest::read(xml.as_bytes()).unwrap();
        assert_eq!(
            read.permissions,
            set(&[
                "android.permission.BLUETOOTH up_to 30",
                "android.permission.CAMERA",
                "android.permission.CAMERA up_to 28",
                "android.permission.INTERNET",
                "android.permission.WRITE_EXTERNAL_STORAGE up_to 28",
            ])
        );
        let write = "android.permission.WRITE_EXTERNAL_STORAGE";
        // What needs it everywhere, or on newer ones too, doesn't have it.
        assert!(!read.has(write) && !read.has(&format!("{write} up_to 29")));
        assert!(read.has(&format!("{write} up_to 28")) && read.has(&format!("{write} up_to 27")));
        assert!(
            read.has("android.permission.CAMERA") && read.has("android.permission.CAMERA up_to 40")
        );
        let line =
            format!("<uses-permission android:name=\"{write}\" android:maxSdkVersion=\"28\" />");
        assert_eq!(line_for(&format!("{write} up_to 28")), line);
        let bad = "<manifest xmlns:android='http://schemas.android.com/apk/res/android' package='a'><uses-permission android:name='p' android:maxSdkVersion='x'/></manifest>";
        assert!(
            Manifest::read(bad.as_bytes())
                .unwrap_err()
                .contains("version")
        );
        let unnamed = "<manifest xmlns:android='http://schemas.android.com/apk/res/android' package='a'><uses-permission android:maxSdkVersion='28'/></manifest>";
        assert!(Manifest::read(unnamed.as_bytes()).is_err());
    }

    #[test]
    fn a_damaged_manifest_never_stops_the_reader() {
        for at in (0..MERGED.len()).filter(|&at| MERGED.is_char_boundary(at)) {
            let _ = Manifest::read(&MERGED.as_bytes()[..at]);
            for other in ["<", ">", "\"", "&", "é", ""] {
                let bad = format!("{}{other}{}", &MERGED[..at], &MERGED[at + 1..]);
                let _ = Manifest::read(bad.as_bytes());
            }
        }
    }
}
