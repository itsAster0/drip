//! The shipped `pdf` plugin: install, Kotlin bindings, test stand-in and privacy.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

fn temp_dir(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("drip-pdf-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out: Output = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[track_caller]
fn good(dir: &Path, args: &[&str]) -> String {
    let (code, out, err) = run(dir, args);
    assert_eq!(code, 0, "{args:?} failed:\nstdout:\n{out}\nstderr:\n{err}");
    format!("{out}{err}")
}

#[test]
fn plugin_add_installs_pdf_and_check_checks_its_kotlin_answer() {
    let dir = temp_dir("add");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    let added = good(&dir, &["plugin", "add", "pdf"]);
    assert!(added.contains("Added pdf"), "{added}");
    assert!(added.contains("Needs a new APK"), "{added}");
    assert!(dir.join("plugins/pdf.drip").is_file());
    assert!(dir.join("plugins/pdf_android/pdf_android.drip").is_file());
    let answer = dir.join("plugins/pdf_android/native/PdfAnswer.kt");
    assert!(answer.is_file());

    fs::write(
        dir.join("main.drip"),
        "use pdf\n\nview Card() { text(\"Hi\") }\n\n\
         fn make() -> text! {\n  \
           let shot = still(Card(), width: 100, height: 100) else fail\n  \
           let doc = Pdf.from_images([shot.image], name: \"report.pdf\", page_size: pdf.A4) else fail\n  \
           return doc.name\n\
         }\n\nfn main() { }\n",
    )
    .unwrap();
    let checked = good(&dir, &["check", "main.drip"]);
    assert!(checked.ends_with("no mistakes\n"), "{checked}");
    let native = good(&dir, &["native", "main.drip", "out"]);
    assert!(native.contains("1 effect"), "{native}");
    let kotlin = fs::read_to_string(dir.join("out/kotlin/pdf.kt")).unwrap();
    assert!(
        kotlin.contains("fun from_images(call: Tries<plugin.pdf.PdfFile>, pages: List<Image>, name: String, page_size: plugin.pdf.PageSize?, limits: plugin.pdf.Limits)"),
        "{kotlin}"
    );
    assert!(kotlin.contains("data class PdfFile("), "{kotlin}");
    assert!(kotlin.contains("data class PageSize("), "{kotlin}");

    let valid = fs::read_to_string(&answer).unwrap();
    fs::write(
        &answer,
        valid.replace(
            "override fun from_images(",
            "override fun from_images_wrong(",
        ),
    )
    .unwrap();
    let (code, out, err) = run(&dir, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert!(
        code != 0
            && said.contains("doesn't override")
            && said.contains("override fun from_images(call: Tries<PdfFile>, pages: List<Image>, name: String, page_size: PageSize?, limits: Limits)"),
        "{said}"
    );

    // The written interface also refuses a private picture.
    fs::write(&answer, valid).unwrap();
    fs::write(
        dir.join("main.drip"),
        "use pdf\n\ntype Shot { file: private Image }\n\n\
         fn make(it: Shot) -> nil! {\n  \
           let doc = Pdf.from_images([it.file]) else fail\n  \
           return\n\
         }\n\nfn main() { }\n",
    )
    .unwrap();
    let (_, out, err) = run(&dir, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert!(said.contains("private"), "{said}");
}

#[test]
fn pdf_test_answer_checks_limits_and_stays_out_of_photos() {
    let dir = temp_dir("answer");
    fs::create_dir_all(dir.join("plugins")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/pdf.drip"),
        dir.join("plugins/pdf.drip"),
    )
    .unwrap();
    fs::write(
        dir.join("main.drip"),
        "use pdf\n\nview Card() { text(\"Hi\") }\n\nfn main() { }\n\n\
         test \"a document has its fields\" {\n  \
           let shot = still(Card(), width: 100, height: 50) else { return check(false) }\n  \
           let doc = Pdf.from_images([shot.image], name: \"report.pdf\", page_size: pdf.A4) else { return check(false) }\n  \
           check(doc.name == \"report.pdf\" && doc.mime == \"application/pdf\" && doc.size > 0)\n\
         }\n\n\
         test \"bad pages and names fail\" {\n  \
           let shot = still(Card(), width: 100, height: 50) else { return check(false) }\n  \
           Pdf.from_images([], name: \"empty.pdf\") else why {\n    \
             check(why.message == \"There are no pages\")\n    \
             Pdf.from_images([shot.image], name: \"../bad.pdf\") else bad {\n      \
               check(bad.message == \"The file name isn't valid\")\n      \
               Pdf.from_images([shot.image, shot.image], limits: pdf.Limits { max_pages: 1 }) else many {\n        \
                 check(many.message == \"At most 1 pages\")\n        \
                 return\n      \
               }\n      \
               return check(false)\n    \
             }\n    \
             return\n  \
           }\n  \
           check(false)\n\
         }\n",
    )
    .unwrap();
    let said = good(&dir, &["test", "main.drip"]);
    assert!(said.ends_with("2 tests: 2 passed\n"), "{said}");
    assert_eq!(good(&dir, &["fmt", "plugins/pdf.drip", "--check"]), "");
    let _ = fs::remove_dir_all(&dir);
}
