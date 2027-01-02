use super::*;

#[test]
fn names_read_like_drip() {
    let all = [
        "loadUrl",
        "setJavaScriptEnabled",
        "getURL",
        "onReceivedHttpError",
        "setDefaultURLHandler",
        "setAccessFromFileURLs",
        "SDK",
        "for",
        "mp3",
        "a$b",
    ];
    let all = all.map(snake);
    assert_eq!(
        all,
        [
            "load_url",
            "set_java_script_enabled",
            "get_url",
            "on_received_http_error",
            "set_default_url_handler",
            "set_access_from_file_urls",
            "sdk",
            "for_",
            "mp3",
            "a_b"
        ]
    );
}

/// As `javap -v -protected` says it, with what the tool reads.
const SAID: &str = r#"Classfile jar:file:/android.jar!/android/a/Page.class
  Last modified Jan 1, 1980; size 1 bytes
public class android.a.Page<T extends java.lang.Object> extends android.a.Above<T> implements android.a.Moves
  minor version: 0
  flags: (0x0021) ACC_PUBLIC, ACC_SUPER
  this_class: #1                          // android/a/Page
  super_class: #2                         // android/a/Above
{
  public static final int FAST;
    descriptor: I
    flags: (0x0019) ACC_PUBLIC, ACC_STATIC, ACC_FINAL
    ConstantValue: int 3

  public int left;
    descriptor: I
    flags: (0x0001) ACC_PUBLIC

  public android.a.Page(android.content.Context);
    descriptor: (Landroid/content/Context;)V
    flags: (0x0001) ACC_PUBLIC
    Code:
      LocalVariableTable:
        Start  Length  Slot  Name   Signature
            0      10     0  this   Landroid/a/Page;
            0      10     1 context   Landroid/content/Context;

  public void loadUrl(java.lang.String);
    descriptor: (Ljava/lang/String;)V
    flags: (0x0001) ACC_PUBLIC
    Code:
      LocalVariableTable:
        Start  Length  Slot  Name   Signature
            0      10     0  this   Landroid/a/Page;
            0      10     1   url   Ljava/lang/String;

  public void loadUrl(java.lang.String, java.util.Map<java.lang.String, java.lang.String>);
    descriptor: (Ljava/lang/String;Ljava/util/Map;)V
    flags: (0x0001) ACC_PUBLIC
    Code:
      LocalVariableTable:
        Start  Length  Slot  Name   Signature
            0      10     0  this   Landroid/a/Page;
            0      10     1   url   Ljava/lang/String;
            0      10     2 headers   Ljava/util/Map;

  public void setClient(android.a.PageClient);
    descriptor: (Landroid/a/PageClient;)V
    flags: (0x0001) ACC_PUBLIC
    Code:
      LocalVariableTable:
        Start  Length  Slot  Name   Signature
            0      10     0  this   Landroid/a/Page;
            0      10     1 client   Landroid/a/PageClient;
    RuntimeInvisibleParameterAnnotations:
      parameter 0:
        0: #16()
          android.annotation.NonNull

  protected void own();
    descriptor: ()V
    flags: (0x0004) ACC_PROTECTED
}
Classfile jar:file:/android.jar!/android/a/PageClient.class
public class android.a.PageClient implements android.a.Hears
  flags: (0x0021) ACC_PUBLIC, ACC_SUPER
  this_class: #1                          // android/a/PageClient
{
  public android.a.PageClient();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC

  public boolean mayOpen(android.a.Page, java.lang.String);
    descriptor: (Landroid/a/Page;Ljava/lang/String;)Z
    flags: (0x0001) ACC_PUBLIC
    Code:
      LocalVariableTable:
        Start  Length  Slot  Name   Signature
            0      10     0  this   Landroid/a/PageClient;
            0      10     1  page   Landroid/a/Page;
            0      10     2   url   Ljava/lang/String;
}
Classfile jar:file:/android.jar!/android/a/Hears.class
public interface android.a.Hears
  flags: (0x0601) ACC_PUBLIC, ACC_INTERFACE, ACC_ABSTRACT
  this_class: #1                          // android/a/Hears
{
  public abstract boolean mayOpen(android.a.Page, java.lang.String);
    descriptor: (Landroid/a/Page;Ljava/lang/String;)Z
    flags: (0x0401) ACC_PUBLIC, ACC_ABSTRACT
    RuntimeInvisibleParameterAnnotations:
      parameter 0:
        0: #16()
          android.annotation.NonNull
      parameter 1:
        0: #17()
          android.annotation.Nullable
}
"#;

const VERSIONS: &str = r#"<api version="3">
<class name="android/a/Page" since="1">
<method name="loadUrl(Ljava/lang/String;)V"/>
<method name="loadUrl(Ljava/lang/String;Ljava/util/Map;)V" since="33"/>
</class>
<class name="android/a/PageClient" since="1">
</class>
</api>"#;

fn made() -> Vec<Class> {
    let mut all = read::classes(SAID);
    let above = all.clone();
    for class in &mut all {
        read::since(class, VERSIONS);
        read::inherit(class, &above);
    }
    all
}

#[test]
fn classes_that_name_each_other_go_into_one_file_and_say_their_types() {
    let all = made();
    let groups = groups(&all);
    let names = |it: &Group| -> Vec<String> { it.1.iter().map(|it| it.name.clone()).collect() };
    let names: Vec<Vec<String>> = groups.iter().map(names).collect();
    let (circle, other) = (
        vec!["android.a.Page", "android.a.PageClient"],
        vec!["android.a.Hears"],
    );
    assert_eq!(names, [circle, other]);
    assert!(drip(&groups, 1).contains("\nuse page\n"));
    let text = drip(&groups, 0);
    for line in [
        "pub type Page { it: os.Value }",
        "pub let FAST = 3",
        "pub fn get_left(it: Page) -> os.Value { os.call(it.it, \"android.a.Page.left\") }",
        "pub fn set_left(it: Page, to: int) -> os.Value { os.call(it.it, \"android.a.Page.left=\", [.Whole(to)]) }",
        "pub fn new_page(context: os.Value) -> Page { Page { it: os.call(.Nothing, \"android.a.Page.new(android.content.Context)\", [context]) } }",
        "pub fn load_url(it: Page, url: text) -> os.Value { os.call(it.it, \"android.a.Page.loadUrl(java.lang.String)\", [.Words(url)]) }",
        "/// Since Android API 33. Older phones do nothing",
        "pub fn load_url_headers(it: Page, url: text, headers: os.Value) -> os.Value { os.call(it.it, \"android.a.Page.loadUrl(java.lang.String,java.util.Map)@33\", [.Words(url), headers]) }",
        "pub fn set_client(it: Page, client: PageClient) -> os.Value { os.call(it.it, \"android.a.Page.setClient(android.a.PageClient)\", [client.it]) }",
        "pub fn may_open(it: PageClient, page: Page, url: text?) -> os.Value { os.call(it.it, \"android.a.PageClient.mayOpen(android.a.Page,java.lang.String)\", [page.it, os.maybe(url)]) }",
        "pub fn when_may_open(does: (Page, os.Value) -> os.Does) -> os.Reply { os.reply_to(\"mayOpen(android.a.Page,java.lang.String)\", does(Page { it: .Input(0) }, .Input(1))) }",
    ] {
        assert!(
            text.lines().any(|it| it == line),
            "no line\n{line}\nin\n{text}"
        );
    }
    assert!(!text.contains("fn own("), "{text}");
    // In one file for all, nothing has to be taken from another one.
    let all = drip(&[("pages".into(), all.iter().collect())], 0);
    assert!(
        all.contains("pub type Hears {") && !all.contains("use page"),
        "{all}"
    );
    assert!(
        all.contains("pub fn hears_may_open(it: Hears, page: Page, "),
        "{all}"
    );
}

#[test]
fn a_class_that_a_script_fills_in_gets_its_kotlin() {
    let all = made();
    let names = |it: &[&str]| -> Vec<String> { it.iter().map(ToString::to_string).collect() };
    let text = kotlin::extended(
        "// First\n",
        "More",
        &names(&["android.a.PageClient"]),
        &all,
    );
    let text = text.unwrap();
    for line in [
        "    fun make(name: String, to: Listening, v: Array<Any?>): Any? = when (name) {",
        "        \"android.a.PageClient\" -> MorePageClient(to)",
        "private class MorePageClient : android.a.PageClient {",
        "    private val to: Listening?",
        "    constructor(to: Listening) : super() { this.to = to }",
        // The interface says which of them can be missing.
        "    override fun mayOpen(v0: android.a.Page, v1: String?): Boolean =",
        "        to.called(\"mayOpen(android.a.Page,java.lang.String)\", arrayOf(v0, v1), Boolean::class.java) { super.mayOpen(v0, v1) } as Boolean",
    ] {
        assert!(
            text.lines().any(|it| it == line),
            "no line\n{line}\nin\n{text}"
        );
    }
    // An interface needs none, and nobody knows this constructor or this class.
    for (name, why) in [
        (
            "android.a.Hears",
            "A script can't fill in `android.a.Hears`",
        ),
        ("android.a.PageClient(int)", "has no constructor `(int)`"),
        ("android.a.None", "Android has no class `android.a.None`"),
        (
            "android.a.PageClient + android.a.Page",
            "besides `android.a.PageClient`: only an interface",
        ),
    ] {
        let said = kotlin::extended("", "More", &names(&[name]), &all).unwrap_err();
        assert!(said.contains(why), "{said}");
    }
    let empty = kotlin::extended("", "More", &[], &all).unwrap();
    assert!(empty.contains("internal object More {"), "{empty}");
}

/// Constructors that need something, and an interface that a class gets besides.
const MADE: &str = r#"Classfile jar:file:/android.jar!/android/c/Moves.class
public abstract class android.c.Moves
  flags: (0x0421) ACC_PUBLIC, ACC_SUPER, ACC_ABSTRACT
  this_class: #1                          // android/c/Moves
{
  public android.c.Moves(int);
    descriptor: (I)V
    flags: (0x0001) ACC_PUBLIC

  protected android.c.Moves(java.lang.String, int...);
    descriptor: (Ljava/lang/String;[I)V
    flags: (0x0084) ACC_PROTECTED, ACC_VARARGS

  public void onEnd();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC
}
Classfile jar:file:/android.jar!/android/c/Moves$Also.class
public interface android.c.Moves$Also
  flags: (0x0601) ACC_PUBLIC, ACC_INTERFACE, ACC_ABSTRACT
  this_class: #1                          // android/c/Moves$Also
{
  public abstract void onAlso(int);
    descriptor: (I)V
    flags: (0x0401) ACC_PUBLIC, ACC_ABSTRACT

  public default void onEnd();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC
}
"#;

#[test]
fn a_class_is_made_with_inputs_and_has_interfaces_besides() {
    let all = read::classes(MADE);
    assert_eq!(
        kotlin::ways(&all[0], &all),
        ["(int)", "(java.lang.String,int[])"]
    );
    let names = [
        "android.c.Moves(int)",
        "android.c.Moves(java.lang.String,int[])",
        "android.c.Moves(int) + android.c.Moves$Also",
    ];
    let text = kotlin::extended("", "More", &names.map(str::to_string), &all).unwrap();
    for part in [
        // One class for both constructors
        "        \"android.c.Moves(int)\" -> MoreMoves(to, v[0] as Int)\n",
        "        \"android.c.Moves(java.lang.String,int[])\" -> MoreMoves(to, v[0] as String?, *(v[1] as IntArray))\n",
        "        \"android.c.Moves(int) + android.c.Moves\\$Also\" -> MoreMoves_(to, v[0] as Int)\n",
        "private class MoreMoves : android.c.Moves {\n    private val to: Listening?\n    constructor(to: Listening, v0: Int) : super(v0) { this.to = to }\n    \
         constructor(to: Listening, v0: String?, vararg v1: Int) : super(v0, *v1) { this.to = to }\n",
        "private class MoreMoves_ : android.c.Moves, android.c.Moves.Also {",
        // Both have it, and the class counts.
        "{ super<android.c.Moves>.onEnd() }",
        "    override fun onAlso(v0: Int) {\n        to.called(\"onAlso(int)\", arrayOf(v0), Void.TYPE) {  }\n",
    ] {
        assert!(text.contains(part), "no\n{part}\nin\n{text}");
    }
    assert_eq!(text.matches("override fun onEnd()").count(), 2, "{text}");
    // One that needs an object of another class around it, or that only its own family sees, can't be made.
    for (how, ways) in [("public static", 2), ("public", 0), ("protected static", 0)] {
        let inner = format!(
            "}}\nInnerClasses:\n  {how} #1= #2 of #3;   // Moves=class android/c/Moves of class android/c/Around\n"
        );
        let all = read::classes(&MADE.replacen("}\n", &inner, 1));
        assert_eq!(kotlin::ways(&all[0], &all).len(), ways, "{how}");
    }
}

/// What stands above a class, as `javap` says it.
const ABOVE: &str = r#"Classfile jar:file:/android.jar!/android/b/Told.class
public class android.b.Told extends android.b.Base<java.lang.String>
  flags: (0x0021) ACC_PUBLIC, ACC_SUPER
  this_class: #1                          // android/b/Told
{
  protected android.b.Told();
    descriptor: ()V
    flags: (0x0004) ACC_PROTECTED

  public void onOwn(java.lang.Class);
    descriptor: (Ljava/lang/Class;)V
    flags: (0x0001) ACC_PUBLIC

  public final void onLast();
    descriptor: ()V
    flags: (0x0011) ACC_PUBLIC, ACC_FINAL

  public java.lang.String toString();
    descriptor: ()Ljava/lang/String;
    flags: (0x0001) ACC_PUBLIC
}
Classfile jar:file:/android.jar!/android/b/Base.class
public abstract class android.b.Base<T extends java.lang.Object> implements android.b.Hears<T>
  flags: (0x0421) ACC_PUBLIC, ACC_SUPER, ACC_ABSTRACT
  this_class: #1                          // android/b/Base
{
  public android.b.Base();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC

  public void onLast();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC

  public void onAbove(int);
    descriptor: (I)V
    flags: (0x0001) ACC_PUBLIC

  public void onOpen(T);
    descriptor: (Ljava/lang/Object;)V
    flags: (0x0001) ACC_PUBLIC
}
Classfile jar:file:/android.jar!/android/b/Bare.class
public abstract class android.b.Bare implements android.b.Hears<java.lang.String>
  flags: (0x0421) ACC_PUBLIC, ACC_SUPER, ACC_ABSTRACT
  this_class: #1                          // android/b/Bare
{
  public android.b.Bare();
    descriptor: ()V
    flags: (0x0001) ACC_PUBLIC
}
Classfile jar:file:/android.jar!/android/b/Hears.class
public interface android.b.Hears<T extends java.lang.Object>
  flags: (0x0601) ACC_PUBLIC, ACC_INTERFACE, ACC_ABSTRACT
  this_class: #1                          // android/b/Hears
{
  public abstract void onOpen(T);
    descriptor: (Ljava/lang/Object;)V
    flags: (0x0401) ACC_PUBLIC, ACC_ABSTRACT
}
"#;

#[test]
fn a_class_passes_on_what_stands_above_it() {
    let all = read::classes(ABOVE);
    let names = |class: &Class| {
        let calls = read::calls(class, &all)?;
        Some(calls.iter().map(Method::key).collect::<Vec<_>>())
    };
    // Not what is `final`, what every object has, or what has a type that only `Base` knows.
    assert_eq!(
        names(&all[0]).unwrap(),
        ["onOwn(java.lang.Class)", "onAbove(int)"]
    );
    // Here somebody has to write `onOpen`, and nobody can.
    assert_eq!(names(&all[2]), None);
    let ways: Vec<usize> = all.iter().map(|it| kotlin::ways(it, &all).len()).collect();
    assert_eq!(ways, [1, 0, 0, 0]);
    let text = kotlin::extended("", "More", &["android.b.Told".into()], &all).unwrap();
    assert!(
        text.contains("override fun onOwn(v0: Class<*>?) {"),
        "{text}"
    );
}

#[test]
fn it_knows_which_names_need_a_class() {
    // With nothing between the quotes, a script can make it without inputs.
    for (name, way) in [
        ("java.util.TimerTask", ""),
        ("android.webkit.WebViewClient", ""),
        ("android.net.ConnectivityManager$NetworkCallback", ""),
        ("android.net.ConnectivityManager$NetworkCallback", "(int)"),
        ("android.telephony.PhoneStateListener", ""),
        ("android.telephony.TelephonyCallback", ""),
        ("android.database.ContentObserver", ""),
        ("android.database.ContentObserver", "(android.os.Handler)"),
        ("android.view.WindowInsetsAnimation$Callback", "(int)"),
        ("android.view.View", "(android.content.Context)"),
    ] {
        let ways = makers(name).unwrap_or_default();
        assert!(ways.contains(&way), "{name}{way} of {ways:?}");
    }
    assert_eq!(
        makers("android.view.WindowInsetsAnimation$Callback").unwrap(),
        ["(int)"]
    );
    // An interface, and what nobody can extend from a script
    for name in [
        "java.lang.Runnable",
        "android.content.Context",
        "android.app.Activity",
        "android.net.Uri",
        "NoPackage",
        "android.webkit",
        "android.webkit.WebView$",
    ] {
        assert_eq!(makers(name), None, "{name}");
    }
}

/// Minimal stored ZIP archive for unit tests of `.aar` central-directory inspection.
fn fake_zip(entries: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for name in entries {
        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        out.extend(b"PK\x03\x04");
        out.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend([0u8; 12]);
        out.extend((name_bytes.len() as u16).to_le_bytes());
        out.extend([0, 0]);
        out.extend(name_bytes);

        central.extend(b"PK\x01\x02");
        central.extend([20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend([0u8; 12]);
        central.extend((name_bytes.len() as u16).to_le_bytes());
        central.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend(offset.to_le_bytes());
        central.extend(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend(central);
    out.extend(b"PK\x05\x06");
    out.extend([0, 0, 0, 0]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend(cd_size.to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[test]
fn aar_entries_finds_classes_and_safe_libs_only() {
    let good = fake_zip(&[
        "AndroidManifest.xml",
        "libs/b.jar",
        "classes.jar",
        "libs/a.jar",
        "libs/../escape.jar",
        "libs/sub/deep.jar",
        "res/values/values.xml",
    ]);
    assert_eq!(
        aar_entries(&good, "lib.aar").unwrap(),
        vec!["classes.jar", "libs/a.jar", "libs/b.jar"]
    );

    let empty = fake_zip(&["AndroidManifest.xml"]);
    assert!(
        aar_entries(&empty, "empty.aar")
            .unwrap_err()
            .contains("has no `classes.jar`")
    );

    assert!(
        aar_entries(b"not a zip", "bad.aar")
            .unwrap_err()
            .contains("isn't a valid `.aar` archive")
    );
}
