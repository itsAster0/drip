package drip.test

import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import drip.demo.DemoActivity
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import plugin.os.Do
import plugin.os.Keep
import plugin.os.Listener
import plugin.os.Reply
import plugin.os.Room
import plugin.os.Rooms
import plugin.os.Value

private fun web(view: View): WebView? = view as? WebView ?: (view as? ViewGroup)?.let { all -> (0 until all.childCount).firstNotNullOfOrNull { web(all.getChildAt(it)) } }

private fun World.web(): WebView? = web(activity.window.decorView)

/** What a script in the page gives, as JSON. */
private fun World.asks(script: String): String {
    val done = CountDownLatch(1)
    var got = ""
    main {
        web()!!.evaluateJavascript(script) {
            got = it
            done.countDown()
        }
    }
    check(done.await(20, TimeUnit.SECONDS)) { "no answer of the page" }
    return got
}

private fun make(name: String, vararg inputs: Value) = Value.Call(Do(Value.Nothing, name, inputs.toList()))
private fun call(on: Value, name: String, vararg inputs: Value) = Value.Call(Do(on, name, inputs.toList()))

private fun World.room(): Room = Rooms.of(activity.engine.plugins!!.app).events

val osTests: List<Pair<String, World.() -> Unit>> = listOf(
    "browse: a web view that only Drip controls" to {
        shows("page onPageFinished https://drip.test/first")
        shows("line onMessage hello from /first")
        main {
            val settings = web()!!.settings
            same(120, settings.textZoom, "the zoom")
            same("Drip", settings.userAgentString, "the name")
            same(true, settings.javaScriptEnabled, "scripts")
            same(false, settings.allowFileAccess, "files")
        }
        same("\"rgb(1, 2, 3)\"", asks("getComputedStyle(document.querySelector('h1')).color"), "the look")
        press("Ask")
        shows("One false true")
        press("Send")
        shows("line onMessage got ping")
        // Where it may not go, it stays.
        asks("document.links[1].click()")
        shows("page shouldOverrideUrlLoading https://else.test/")
        same("\"First\"", asks("document.getElementById('it').textContent"))
        // This page comes from the script, while Android waits for it.
        // Only what a finger opened can be gone back from.
        val (x, y) = asks("(() => { const it = document.links[0].getBoundingClientRect(); return (it.x + it.width / 2) + ' ' + (it.y + it.height / 2) })()")
            .trim('"').split(' ').map { it.toFloat() }
        val at = main { IntArray(2).also(web()!!::getLocationInWindow) }
        val scale = main { web()!!.resources.displayMetrics.density }
        tap((at[0] + x * scale).toInt(), (at[1] + y * scale).toInt())
        shows("line onMessage hello from /second")
        same("\"Second\"", asks("document.getElementById('it').textContent"))
        press("Back")
        until("the first page") { web()!!.url == "https://drip.test/first" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "browse: an edit changes a setting, the look and a script" to {
        shows("line onMessage hello from /first")
        val before = main { web() }
        activity.engine.edit(runner.context.assets.open("browse2").use { it.readBytes() })
        until("the new zoom") { web()?.settings?.textZoom == 150 }
        // The page that is open stays as it is. The next one is dressed anew.
        main { web()!!.reload() }
        until("the new title") { web()?.title == "Two" }
        same("\"rgb(4, 5, 6)\"", asks("getComputedStyle(document.querySelector('h1')).color"), "the look")
        check(main { web() } === before) { "the web view was made again" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "browse: web views that come and go leave none" to {
        val all = ArrayList<WeakReference<WebView>>()
        until("the web view") { web() != null }
        repeat(40) {
            main { all += WeakReference(web()!!) }
            press("Toggle")
            until("no web view") { web() == null }
            press("Toggle")
            until("the next one") { web() != null }
        }
        press("Toggle")
        until("no web view") { web() == null }
        same(emptySet<String>(), main { Rooms.of(activity.engine.plugins!!.app).names.keys.toSet() }, "what is kept")
        until("the web views to go. ${all.count { it.get() != null }} are left", 60) {
            Runtime.getRuntime().gc()
            all.count { it.get() != null } <= 1
        }
    },
    "browse: after another activity there is a new web view, and the old one goes" to {
        shows("line onMessage hello from /first")
        val old = main { WeakReference(web()!!) }
        recreate()
        until("the new web view") { web() != null && web() !== old.get() }
        until("its page") { web()!!.title == "One" }
        until("the end of the old one", 60) {
            Runtime.getRuntime().gc()
            old.get() == null
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "browse: what can't be done says why, and the app goes on" to {
        until("the web view") { web() != null }
        press("Wrong")
        shows("wrong xxxxxxx")
        val said = DemoActivity.troubles.filter { "`os` can't do" in it }
        same(
            listOf(
                "`android.no.Such.thing()`: this phone has no class `android.no.Such`",
                "`java.lang.Math.nothing(int)`: this phone has no `java.lang.Math.nothing(int)`",
                "`java.lang.Math.abs(int)`: a `text`, for a `int`",
                "`java.lang.Math.abs(int)`: it takes 1 inputs, and got 0",
                "`java.lang.Integer.parseInt(java.lang.String)`: java.lang.NumberFormatException",
                "`java.lang.Object.hashCode()`: there is nothing to call it on",
                "`java.lang.String.length()`: java.lang.NullPointerException",
            ).map { "`os` can't do $it" },
            said.map { it.substring(it.indexOf("`os`")) },
        )
        press("Ask")
        until("an answer") { renderer.view.words().any { it.endsWith(" true") } }
    },
    "browse: what a step costs" to {
        until("the web view") { web() != null }
        val room = room()
        val settings = call(Value.Kept(Keep("page", Value.Nothing, false)), "android.webkit.WebView.getSettings()")
        main { room.work(settings) }
        val steps = List(50) { call(settings, "android.webkit.WebSettings.setTextZoom(int)", Value.Whole(100L + it)) }
        fun round() = main {
            val began = System.nanoTime()
            for (step in steps) room.step(step)
            (System.nanoTime() - began) / 1000
        }
        fun direct() = main {
            val began = System.nanoTime()
            for (at in 0 until 50) web()!!.settings.textZoom = 100 + at
            (System.nanoTime() - began) / 1000
        }
        val first = round()
        val both = List(50) { round() to direct() }
        val bridge = both.map { it.first }.sorted()[25]
        val without = both.map { it.second }.sorted()[25]
        val pure = make("java.lang.Math.abs(int)", Value.Whole(-1))
        val each = main {
            val began = System.nanoTime()
            repeat(10_000) { room.work(pure) }
            (System.nanoTime() - began) / 10_000
        }
        android.util.Log.i("drip", "os: 50 settings took $first µs at first, $bridge µs later and $without µs from Kotlin, and one call $each ns")
        check(first < 5000) { "50 settings took $first µs" }
        check(bridge - without < 2500) { "50 settings took $bridge µs, and $without µs from Kotlin" }
    },
    "browse: what the app doesn't allow is refused, and nothing leads around it" to {
        val room = room()
        fun refused(value: Value, type: String) = main {
            val why = try {
                room.work(value)
                "nothing"
            } catch (error: Exception) {
                room.why(error)
            }
            check("the app doesn't allow `$type`" in why) { "$type: $why" }
        }
        refused(make("android.telephony.TelephonyManager.toString()"), "android.telephony.TelephonyManager")
        refused(make("android.content.Intent.new()"), "android.content.Intent")
        refused(make("java.lang.Runtime.getRuntime()"), "java.lang.Runtime")
        refused(make("java.lang.System.exit(int)", Value.Whole(0)), "java.lang.System")
        refused(make("dalvik.system.DexFile.new(java.lang.String)", Value.Words("x")), "dalvik.system.DexFile")
        refused(Value.Type("java.lang.Runtime"), "java.lang.Runtime")
        refused(Value.Hears(Listener("java.lang.reflect.InvocationHandler", "", emptyList())), "java.lang.reflect.InvocationHandler")
        // An object that Android gives is no way around it.
        val type = call(Value.Words("a"), "java.lang.Object.getClass()")
        refused(call(type, "java.lang.Class.forName(java.lang.String)", Value.Words("java.lang.Runtime")), "java.lang.Class")
        val loader = make("android.webkit.WebView.getWebViewClassLoader()")
        refused(call(loader, "java.lang.ClassLoader.loadClass(java.lang.String)", Value.Words("java.lang.Runtime")), "java.lang.ClassLoader")
        // A name that isn't one doesn't get through either.
        refused(make("android.webkitx.Thing.a()"), "android.webkitx.Thing")
        refused(make(".a()"), "")
        val all = drip.plugin.AndroidNames(listOf("all"), emptyList(), listOf("java.lang.Runtime"))
        same(listOf(true, false), listOf(all.may("android.content.Intent"), all.may("java.lang.Runtime")))
        val none = drip.plugin.AndroidNames(emptyList(), listOf("java.util"), emptyList())
        same(listOf(false, true, false), listOf(none.may("android.content.Intent"), none.may("java.util.ArrayList"), none.may("java.utilx.A")))
    },
    "browse: listeners, choices and values" to {
        val room = room()
        fun work(value: Value) = main { room.work(value) }
        same(3, work(make("java.lang.Math.max(int,int)", Value.Whole(2), Value.Whole(3))))
        same(2.5, work(make("java.lang.Math.max(double,double)", Value.Part(2.5), Value.Whole(1))))
        same(-0x1000000, work(make("android.graphics.Color.valueOf(int)", Value.Whole(0xFF000000)).let { call(it, "android.graphics.Color.toArgb()") }))
        same("b", work(make("pick", make("same", Value.Whole(1), Value.Whole(2)), Value.Words("a"), Value.Words("b"))))
        same(true, work(make("among", Value.Many(listOf(Value.Words("a"), Value.Words("b"))), Value.Words("b"))))
        val sorted = Value.Hears(Listener("java.util.Comparator", "", listOf(Reply("compare(java.lang.Object,java.lang.Object)", emptyList(), null, call(Value.Input(1), "java.lang.String.compareTo(java.lang.String)", Value.Input(0)), 0))))
        val list = make("java.util.ArrayList.new(java.util.Collection)", Value.Many(listOf("a", "c", "b").map { Value.Words(it) }))
        work(Value.Kept(Keep("list", list, false)))
        work(make("java.util.Collections.sort(java.util.List,java.util.Comparator)", Value.Kept(Keep("list", Value.Nothing, false)), sorted))
        same(listOf("c", "b", "a"), work(Value.Kept(Keep("list", Value.Nothing, false))))
        // Nobody answers, so after a while Android gets what is written there.
        val waits = Value.Hears(Listener("java.util.Comparator", "", listOf(Reply("compare(java.lang.Object,java.lang.Object)", emptyList(), emptyList(), Value.Whole(1), 50))))
        val began = android.os.SystemClock.uptimeMillis()
        same(1, work(call(waits, "java.util.Comparator.compare(java.lang.Object,java.lang.Object)", Value.Words("a"), Value.Words("b"))))
        val took = android.os.SystemClock.uptimeMillis() - began
        check(took in 45..1000) { "it waited $took ms" }
        work(make("drop", Value.Words("list")))
        same(null, work(Value.Kept(Keep("list", Value.Nothing, false))))
        val rect = Value.Kept(Keep("rect", make("android.graphics.Rect.new()"), false))
        work(call(rect, "android.graphics.Rect.left=", Value.Whole(7)))
        same(7, work(call(rect, "android.graphics.Rect.left")))
        // Only from a version of Android on that no phone has yet, so it does nothing and gives nothing, and neither does what is called on it.
        val later = make("java.lang.Math.no(int)@9999", Value.Whole(1))
        same("TooNew", work(later)!!.javaClass.simpleName)
        same("TooNew", work(call(later, "java.lang.Object.toString()@9999"))!!.javaClass.simpleName)
        same(4, work(make("java.lang.Math.abs(int)@26", Value.Whole(-4))))
        for (type in listOf("WebViewClient", "WebChromeClient", "ServiceWorkerClient", "WebMessagePort\$WebMessageCallback")) {
            same("android.webkit.$type", work(Value.Hears(Listener("android.webkit.$type", "", emptyList())))!!.javaClass.superclass!!.name)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
)
