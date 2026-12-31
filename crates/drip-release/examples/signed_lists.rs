//! For the tests on the emulator, which have no `drip-server`: signs lists that only a server gives to phones. `tools/apk` runs it.
//! `signed_lists <project> <out>` writes `<out>/<name>/<short name>/0.list` for each of them.

use std::path::Path;
use std::{env, fs};

use drip_engine::release::{List, WayBack};
use drip_release::Keys;

type Any = Box<dyn std::error::Error>;

fn main() -> Result<(), Any> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [project, out] = &args[..] else {
        return Err("signed_lists <project> <out>".into());
    };
    let release = Path::new(project).join("release");
    let read = |path: &Path| -> Result<List, Any> { Ok(List::decode(&fs::read(path)?)?) };
    let app = read(&release.join("builds/1.list"))?;
    let short_name = app.short_name();
    let sent = |number: u64| read(&release.join(format!("sent/{number}-{short_name}.list")));
    let keys = Keys::new(Path::new(project));
    let preview = |number: u64| {
        sent(number).map(|it| List {
            preview: Some("login-fix".into()),
            ..it
        })
    };
    // From one of them back to the code of another, or to the app for 0.
    let back = |from: List, to: u64| -> Result<List, Any> {
        let code = match to {
            0 => List {
                files: vec![],
                to_app: true,
                ..from.clone()
            },
            _ => sent(to)?,
        };
        Ok(List {
            number: from.number,
            made_at: from.made_at,
            important_at: 0,
            urgent_at: 0,
            notes: Default::default(),
            preview: from.preview,
            way_back: Some(WayBack {
                from: from.number,
                to,
            }),
            ..code
        })
    };
    let all = [
        ("back-5-2", back(sent(5)?, 2)?),
        ("back-2-app", back(sent(2)?, 0)?),
        ("preview-2", preview(2)?),
        ("back-preview-2-app", back(preview(2)?, 0)?),
        (
            "repair-5",
            List {
                restore: [("main.taps".into(), (2, 2))].into(),
                ..sent(5)?
            },
        ),
    ];
    for (name, list) in all {
        let signed = keys.signed(None, &list.encode()?)?;
        let folder = Path::new(out).join(name).join(&short_name);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("0.list"), signed)?;
    }
    Ok(())
}
