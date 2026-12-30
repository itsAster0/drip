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
        class.calls = read::calls(class, &above);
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
    let text = kotlin::extended("// First\n", "More", &all[1..2]).unwrap();
    for line in [
        "    val all: Map<String, (Listening) -> Any> = mapOf(",
        "        \"android.a.PageClient\" to ::MorePageClient,",
        "private class MorePageClient(private val to: Listening?) : android.a.PageClient() {",
        // The interface says which of them can be missing.
        "    override fun mayOpen(v0: android.a.Page, v1: String?): Boolean =",
        "        to.called(\"mayOpen(android.a.Page,java.lang.String)\", arrayOf(v0, v1), Boolean::class.java) { super.mayOpen(v0, v1) } as Boolean",
    ] {
        assert!(
            text.lines().any(|it| it == line),
            "no line\n{line}\nin\n{text}"
        );
    }
    // An interface needs none, and one without a constructor for it can't have any.
    for at in [0, 2] {
        let why = kotlin::extended("", "More", &all[at..=at]).unwrap_err();
        assert!(
            why.starts_with("A script can't fill in `android.a."),
            "{why}"
        );
    }
    let empty = kotlin::extended("", "More", &[]).unwrap();
    assert!(empty.contains("internal object More {"), "{empty}");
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
    let fits: Vec<bool> = all.iter().map(|it| kotlin::fits(it, &all)).collect();
    assert_eq!(fits, [true, false, false, false]);
    let mut told = all[0].clone();
    told.calls = read::calls(&told, &all);
    let text = kotlin::extended("", "More", &[told]).unwrap();
    assert!(
        text.contains("override fun onOwn(v0: Class<*>?) {"),
        "{text}"
    );
}

#[test]
fn it_knows_which_names_need_a_class() {
    for (name, yes) in [
        ("java.util.TimerTask", true),
        ("android.webkit.WebViewClient", true),
        ("android.net.ConnectivityManager$NetworkCallback", true),
        ("android.telephony.PhoneStateListener", true),
        // An interface, and what nobody can extend from a script
        ("java.lang.Runnable", false),
        ("android.content.Context", false),
        ("android.app.Activity", false),
        ("android.net.Uri", false),
        ("NoPackage", false),
        ("android.webkit", false),
    ] {
        assert_eq!(is_class(name), yes, "{name}");
    }
}
