package drip.test

import android.app.Notification
import android.content.ComponentName
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.SharedPreferences
import android.os.Build
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import drip.demo.DemoActivity
import java.io.File
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.json.JSONObject
import plugin.notices_android.NoticesBoot
import plugin.os.Do
import plugin.os.Keep
import plugin.os.Kept
import plugin.os.Listener
import plugin.os.OsAnswer
import plugin.os.Reply
import plugin.os.Room
import plugin.os.Rooms
import plugin.os.Value
import plugin.os.ValueKind

private fun web(view: View): WebView? = view as? WebView ?: (view as? ViewGroup)?.let { all -> (0 until all.childCount).firstNotNullOfOrNull { web(all.getChildAt(it)) } }

private fun World.web(): WebView? = web(activity.window.decorView)

private fun shownView(view: WebView?): WebView = view ?: throw Wrong("no WebView")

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
    "browse: a web view ends with the app" to {
        shows("line onMessage hello from /first")
        val old = main { web()!! }
        // Android gives no address for one that has ended.
        restart { same(null, main { old.url }, "the address") }
        until("the next one") { web()?.title == "One" }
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
    "awake: a button of a notice reaches a closed app, all from Drip" to {
        if (android.os.Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        press("Notice")
        val button = notice("Hello").actions.single()
        same("Fine", button.title.toString())
        restart {
            button.actionIntent.send()
            until("the press") { "broadcast awake.button Hello" in saved() }
        }
        shows("broadcast awake.button Hello")
        // Next to the open app too, and as often as it's pressed.
        button.actionIntent.send()
        until("the second") { renderer.view.words().count { it == "broadcast awake.button Hello" } == 2 }
        shows("problem ")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        notices.cancelAll()
    },
    "awake: a job that a script planned runs in a closed app, which uses Android there" to {
        if (android.os.Build.VERSION.SDK_INT >= 33) runner.uiAutomation.grantRuntimePermission("drip.demo", NOTIFICATIONS)
        fun planned(id: Int) = scheduler.allPendingJobs.firstOrNull { it.id == id }
        press("Plan")
        until("the plans") { planned(7) != null && planned(8) != null }
        same("awake.job", planned(7)!!.extras.getString("name"))
        restart {
            begins(planned(7)!!)
            until("the job") { "job awake.job" in saved() }
            same("The app was closed", notice("From a job").extras.getCharSequence("android.text").toString())
        }
        until("the end of the job") { planned(7) == null }
        // This one plans itself once more.
        begins(planned(8)!!)
        shows("job awake.again ")
        until("the next one") { planned(8) != null }
        android.os.SystemClock.sleep(1000)
        begins(planned(8)!!)
        until("the end") { planned(8) == null }
        same(2, renderer.view.words().count { it == "job awake.again " })
        shows("problem ")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        notices.cancelAll()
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
        // Once and never again, so whatever else the phone does counts too. More than a frame would be wrong in any case (Android 8's WebView cold start is slower).
        check(first < if (Build.VERSION.SDK_INT >= 28) 16_000 else 50_000) { "50 settings took $first µs" }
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
        refused(make("android.nfc.NfcManager.toString()"), "android.nfc.NfcManager")
        refused(make("android.media.MediaPlayer.new()"), "android.media.MediaPlayer")
        refused(make("java.lang.Runtime.getRuntime()"), "java.lang.Runtime")
        refused(make("java.lang.System.exit(int)", Value.Whole(0)), "java.lang.System")
        refused(make("dalvik.system.DexFile.new(java.lang.String)", Value.Words("x")), "dalvik.system.DexFile")
        refused(Value.Type("java.lang.Runtime"), "java.lang.Runtime")
        refused(Value.Hears(Listener("java.lang.reflect.InvocationHandler", emptyList(), emptyList(), "", emptyList())), "java.lang.reflect.InvocationHandler")
        // An object that Android gives is no way around it.
        val type = call(Value.Words("a"), "java.lang.Object.getClass()")
        refused(call(type, "java.lang.Class.forName(java.lang.String)", Value.Words("java.lang.Runtime")), "java.lang.Class")
        val loader = call(Value.App, "android.content.Context.getClassLoader()")
        refused(call(loader, "java.lang.ClassLoader.loadClass(java.lang.String)", Value.Words("java.lang.Runtime")), "java.lang.ClassLoader")
        // The app's own classes work when they are on the list, and what the engine is made of never does.
        same("drip.demo.DemoApp", (main { room.work(Value.Type("drip.demo.DemoApp")) } as Class<*>).name)
        refused(Value.Type("drip.demo.DemoActivity"), "drip.demo.DemoActivity")
        refused(Value.Type("drip.engine.Engine"), "drip.engine.Engine")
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
        val sorted = Value.Hears(Listener("java.util.Comparator", emptyList(), emptyList(), "", listOf(Reply("compare(java.lang.Object,java.lang.Object)", emptyList(), null, call(Value.Input(1), "java.lang.String.compareTo(java.lang.String)", Value.Input(0)), 0, null))))
        val list = make("java.util.ArrayList.new(java.util.Collection)", Value.Many(listOf("a", "c", "b").map { Value.Words(it) }))
        work(Value.Kept(Keep("list", list, false)))
        work(make("java.util.Collections.sort(java.util.List,java.util.Comparator)", Value.Kept(Keep("list", Value.Nothing, false)), sorted))
        same(listOf("c", "b", "a"), work(Value.Kept(Keep("list", Value.Nothing, false))))
        // What the script doesn't name does what the interface does by itself.
        val both = listOf(Value.Words("a"), Value.Words("b"))
        val turned = call(sorted, "java.util.Comparator.reversed()")
        same(listOf(1, -1), listOf(sorted, turned).map { work(call(it, "java.util.Comparator.compare(java.lang.Object,java.lang.Object)", *both.toTypedArray())) })
        val kept = Value.Kept(Keep("sorts", sorted, false))
        same(true, work(call(kept, "java.util.Comparator.equals(java.lang.Object)", kept)))
        same(false, work(call(kept, "java.util.Comparator.equals(java.lang.Object)", sorted)))
        work(make("drop", Value.Words("sorts")))
        // Android gives a list to new phones' listeners, and the interface goes through it.
        if (android.os.Build.VERSION.SDK_INT >= 31) {
            val heard = java.util.concurrent.atomic.AtomicInteger()
            val one = "onLocationChanged(android.location.Location)"
            val listener = Room(room.rooms, null, activity) { heard.incrementAndGet() }.let {
                main { it.work(Value.Hears(Listener("android.location.LocationListener", emptyList(), emptyList(), "", listOf(Reply(one, emptyList(), emptyList(), null, 0, null))))) }
            } as android.location.LocationListener
            main { listener.onLocationChanged(listOf(android.location.Location("a"), android.location.Location("b"))) }
            same(2, heard.get(), "locations")
        }
        // Nobody answers, so after a while Android gets what is written there.
        val waits = Value.Hears(Listener("java.util.Comparator", emptyList(), emptyList(), "", listOf(Reply("compare(java.lang.Object,java.lang.Object)", emptyList(), emptyList(), Value.Whole(1), 50, null))))
        val began = android.os.SystemClock.uptimeMillis()
        same(1, work(call(waits, "java.util.Comparator.compare(java.lang.Object,java.lang.Object)", Value.Words("a"), Value.Words("b"))))
        val took = android.os.SystemClock.uptimeMillis() - began
        check(took in 45..1000) { "it waited $took ms" }
        // The first one that fits counts, and without any, Android does what it does by itself.
        val same = make("same", Value.Input(0), Value.Words("a"))
        val picky = Value.Hears(Listener("java.util.Comparator", emptyList(), emptyList(), "", listOf(same to 1L, make("isnt", make("same", Value.Input(0), Value.Words("z"))) to 2L).map { (test, gives) ->
            Reply("compare(java.lang.Object,java.lang.Object)", emptyList(), null, Value.Whole(gives), 0, test)
        }))
        same(listOf(1, 2, 0), listOf("a", "b", "z").map { work(call(picky, "java.util.Comparator.compare(java.lang.Object,java.lang.Object)", Value.Words(it), Value.Words("b"))) })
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
            same("android.webkit.$type", work(Value.Hears(Listener("android.webkit.$type", emptyList(), emptyList(), "", emptyList())))!!.javaClass.superclass!!.name)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "fills: classes that only this app fills in" to {
        press("Observe")
        shows("heard changed")
        press("Read")
        shows("given 42")
        press("Time")
        shows("ran ran")
        // Its constructor takes a number, and Android asks it for that (WindowInsetsAnimation is API 30+).
        if (Build.VERSION.SDK_INT >= 30) {
            press("Mode")
            shows("mode 1")
            press("Bars")
            shows("bars moved")
        }
        // A class with two interfaces besides. Android looks at which ones it has (TelephonyCallback is API 31+).
        if (Build.VERSION.SDK_INT >= 31) {
            press("Phone")
            shows("phone signal")
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        // One that the app may use, but that no file fills in, so the APK has no class for it. A new APK is the only way, and the message says so.
        fun made(type: String) = runCatching { main { room().work(Value.Hears(Listener(type, emptyList(), emptyList(), "", emptyList()))) } }.exceptionOrNull()?.let(room()::why)
        same(null, made("java.util.TimerTask"))
        val why = made("android.database.DataSetObservable") ?: throw Wrong("it's there")
        check("this app has no class that extends `android.database.DataSetObservable`" in why) { why }
        // Nor for another constructor or other interfaces of a class that is there.
        fun other(it: Listener) = runCatching { main { room().work(Value.Hears(it)) } }.exceptionOrNull()?.let(room()::why).orEmpty()
        val task = "java.util.TimerTask"
        val also = other(Listener(task, emptyList(), listOf("java.lang.Runnable", "java.util.Comparator"), "", emptyList()))
        check("no class that extends `$task + java.lang.Runnable + java.util.Comparator`" in also) { also }
        if (Build.VERSION.SDK_INT >= 30) {
            val moves = "android.view.WindowInsetsAnimation\$Callback(int)"
            val few = other(Listener(moves, emptyList(), emptyList(), "", emptyList()))
            check("`$moves` takes 1 inputs, and got 0" in few) { few }
        }
        // An interface with others besides needs no class.
        val both = main { room().work(Value.Hears(Listener("java.lang.Runnable", emptyList(), listOf("java.util.Comparator"), "", emptyList()))) }
        check(both is Runnable && both is Comparator<*>) { "not both" }
    },
    "browse: things of Android are compared, and nothing takes the place of what was kept" to {
        val room = room()
        fun work(value: Value) = main { room.work(value) }
        fun kept(name: String) = Value.Kept(Keep(name, Value.Nothing, false))
        fun rect(left: Long) = make("android.graphics.Rect.new(int,int,int,int)", Value.Whole(left), Value.Whole(0), Value.Whole(9), Value.Whole(9))
        work(Value.Kept(Keep("one", make("java.lang.Object.new()"), true)))
        work(Value.Kept(Keep("two", make("java.lang.Object.new()"), true)))
        same(listOf(true, false, false, false), listOf(kept("one"), kept("two"), Value.Nothing, Value.Words("a")).map { work(make("same", kept("one"), it)) })
        same(listOf(true, false), listOf(1L, 2L).map { work(make("same", rect(1), rect(it))) })
        same(listOf(true, false), listOf(kept("two"), make("java.lang.Object.new()")).map { work(make("among", Value.Many(listOf(kept("one"), kept("two"))), it)) })
        // Asked anew, and this time there is nothing.
        same(null, work(Value.Kept(Keep("one", Value.Nothing, true))))
        same(null, work(kept("one")))
        same(false, "one" in room.rooms.names.keys)
        work(make("drop", Value.Words("two")))
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "browse: what `hear` began is stopped once, however it ends" to {
        val app = drip.plugin.App(activity.applicationContext)
        val answers = java.util.concurrent.LinkedBlockingQueue<String>()
        val reached = java.util.concurrent.LinkedBlockingQueue<Any>()
        app.outlet = object : drip.plugin.Outlet {
            override fun answer(call: Long, results: List<Any?>) {
                answers += if (results[0] == true) "failed" else "answer"
            }
            override fun happened(event: String, inputs: List<Any?>) {
                if (event == "os.Os.reached") reached += inputs.single()!!
            }
            override fun trouble(why: String) = Unit
        }
        app.names = drip.plugin.AndroidNames(listOf("all"), emptyList(), emptyList())
        val answer = OsAnswer(app)
        val rooms = Rooms.of(app)
        val ends = java.util.concurrent.atomic.AtomicInteger()
        main { rooms.events.kept["ends"] = ends; rooms.names["ends"] = rooms.events }
        val counted = call(Value.Kept(Keep("ends", Value.Nothing, false)), "java.util.concurrent.atomic.AtomicInteger.incrementAndGet()")
        val runs = Value.Hears(Listener("java.lang.Runnable", emptyList(), emptyList(), "", listOf(Reply("run()", emptyList(), listOf(Value.Words("yes")), null, 0, null))))
        val mine = Value.Kept(Keep("mine", runs, false))
        var number = 0L
        fun begin(vararg steps: Value, apart: Boolean = false): Long {
            app.begins(++number)
            answer.hear(drip.plugin.Tries(number, app, "os.Os.hear", false, drip.plugin.Kinds.list(ValueKind)), steps.toList(), apart, listOf(counted))
            return number
        }
        fun ended(times: Int) {
            until("$times ends") { ends.get() == times }
            settle()
            same(times, ends.get())
            same(setOf("ends"), rooms.names.keys.toSet(), "what is kept")
        }
        // It answers in the middle of its steps, and those after it are still done first.
        for (apart in listOf(false, true)) {
            begin(call(mine, "java.lang.Runnable.run()"), call(mine, "java.lang.Runnable.run()"), apart = apart)
            same("answer", answers.poll(5, java.util.concurrent.TimeUnit.SECONDS))
            ended(if (apart) 2 else 1)
        }
        begin(mine, make("java.lang.Integer.parseInt(java.lang.String)", Value.Words("x")))
        same("failed", answers.poll(5, java.util.concurrent.TimeUnit.SECONDS))
        ended(3)
        // Nobody waits any more, while it does and before it has begun.
        val open = begin(mine)
        until("the listener") { "mine" in rooms.names.keys }
        app.cancelled(open)
        ended(4)
        main { app.cancelled(begin(mine)) }
        ended(4)
        same(null, answers.poll(300, java.util.concurrent.TimeUnit.MILLISECONDS))

        // What counts only in front ends when the user leaves, and also when the engine ends in front.
        val begun = Value.Kept(Keep("begun", make("java.lang.Object.new()"), false))
        val stops = listOf(counted, make("drop", Value.Words("begun")))
        answer.in_front(listOf(begun), stops)
        ended(4)
        main { app.visibility(true) }
        answer.in_front(listOf(begun), stops)
        until("it to begin") { "begun" in rooms.names.keys }
        main { app.visibility(false) }
        ended(5)
        main { app.visibility(true) }
        answer.in_front(listOf(begun), stops)
        app.ended()
        ended(6)

        // Whether servers answer is heard only while somebody wants to know.
        app.serverAnswered(true)
        answer.listening("Os.reached", true)
        main {}
        app.serverAnswered(false)
        same(false, reached.poll(5, java.util.concurrent.TimeUnit.SECONDS))
        answer.listening("Os.reached", false)
        main {}
        app.serverAnswered(true)
        same(null, reached.poll(300, java.util.concurrent.TimeUnit.MILLISECONDS))
    },
    "site: a page of `web` with its style, scripts, messages and settings" to {
        shows("First https://drip.test/first")
        shows("says begins")
        same("\"rgb(1, 2, 3)\"", asks("getComputedStyle(document.querySelector('h1')).color"), "the look")
        // Android tells of a page more than once, and each script runs once.
        same("\"1 yes\"", asks("window.early + ' ' + document.body.dataset.last"), "the scripts")
        main {
            val settings = web()!!.settings
            same(listOf(120, true, true, false, false, 1), settings.run { listOf(textZoom, javaScriptEnabled, domStorageEnabled, allowFileAccess, allowContentAccess, mixedContentMode) }, "the settings")
        }
        press("Send")
        shows("says got ping")
        press("Ask")
        shows("title \"First\"")
        val before = main { web() }
        press("Blue")
        val end = android.os.SystemClock.uptimeMillis() + 10_000
        while (asks("getComputedStyle(document.querySelector('h1')).color") != "\"rgb(0, 0, 255)\"") check(android.os.SystemClock.uptimeMillis() < end) { "the look stayed" }
        check(main { web() } === before) { "the web view was made again" }
        same("\"1\"", asks("'' + window.early"), "the page was loaded again")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: only its own sites open in a page" to {
        shows("says begins")
        touch("out")
        shows("outside https://else.test/ true")
        asks("location.href = 'https://else.test/more'")
        shows("outside https://else.test/more false")
        // The name of the site before another one, or behind it
        for (trick in listOf("https://drip.test@else.test/", "https://else.test/https://drip.test/", "https://drip.test.else.test/", "http://drip.test/", "https://drip.test:444/")) {
            asks("location.href = '$trick'")
            shows("outside $trick false")
        }
        // Android doesn't ask before a form goes somewhere.
        asks("document.getElementById('form').submit()")
        shows("outside https://else.test/form false")
        android.os.SystemClock.sleep(1000)
        same("First https://drip.test/first", main { "${web()!!.title} ${web()!!.url}" }, "a form went to another site")
        same("\"First\"", asks("document.querySelector('h1').textContent"), "the page")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: links, the way back, and a page that isn't there" to {
        shows("says begins")
        touch("on")
        shows("Second https://drip.test/second")
        shows("can go back")
        press("Back")
        shows("First https://drip.test/first")
        touch("sub")
        shows("Shop https://a.shop.test/x")
        // Serve a real HTTP 404 locally: older WebView (Chrome 69 on Android 8) omits onReceivedHttpError for shouldInterceptRequest responses.
        val http = java.net.ServerSocket().apply {
            reuseAddress = true
            bind(java.net.InetSocketAddress("127.0.0.1", 18404))
        }
        val serve = Thread {
            while (!http.isClosed) {
                val client = runCatching { http.accept() }.getOrNull() ?: break
                runCatching {
                    client.use { socket ->
                        val reader = socket.getInputStream().bufferedReader()
                        while (true) if (reader.readLine().isNullOrEmpty()) break
                        val body = "<title>None</title>"
                        socket.getOutputStream().write(
                            "HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n$body".toByteArray(),
                        )
                        socket.getOutputStream().flush()
                    }
                }.let {}
            }
        }.apply { isDaemon = true; start() }
        try {
            asks("location.href = 'http://127.0.0.1:18404/none'")
            shows("trouble refused 404")
            press("Back")
            until("no trouble") { renderer.view.words().none { it.startsWith("trouble") } }
        } finally {
            runCatching { http.close() }.let {}
            serve.join(1000)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: a finger that pulls the page down goes to what is around it, and only at the top" to {
        shows("says begins")
        fun pull() {
            val (x, y) = main { IntArray(2).also(web()!!::getLocationInWindow).let { it[0] + web()!!.width / 3 to it[1] + 20 } }
            val way = main { web()!!.height * 4 / 5 }
            down(x, y)
            move(x, y, x, y + way)
            up(x, y + way)
        }
        pull()
        shows("pulled")
        touch("on")
        shows("Second https://drip.test/second")
        asks("scrollTo(0, 500)")
        until("the scroll") { web()!!.scrollY > 400 }
        val before = main { web()!!.scrollY }
        pull()
        until("the page to scroll") { web()!!.scrollY < before - 50 }
        same(1, main { renderer.view.words().count { it == "pulled" } }, "pulls")
    },
    "site: a page that the app has, and a server that doesn't answer" to {
        shows("says begins")
        press("Own")
        shows("Own https://drip.test/first")
        same("\"rgb(1, 2, 3)\"", asks("getComputedStyle(document.querySelector('h1')).color"), "the look")
        press("Send")
        shows("says got ping")
        asks("location.href = '/silent'")
        shows("trouble silent -2")
    },
    "site: a file to load, and one that the user picks" to {
        shows("says begins")
        touch("load")
        shows("file some.zip application/zip")
        touch("pdf")
        shows("file 19.pdf application/octet-stream")
        // Another app answers with two files, and one time with a file of this app.
        fun answers(vararg files: String) {
            val all = files.map { android.content.ClipData.Item(android.net.Uri.parse(it)) }
            val clip = android.content.ClipData("files", arrayOf("text/plain"), all[0]).also { for (one in all.drop(1)) it.addItem(one) }
            val answer = android.app.Instrumentation.ActivityResult(android.app.Activity.RESULT_OK, android.content.Intent().apply { clipData = clip; data = all[0].uri })
            val monitor = object : android.app.Instrumentation.ActivityMonitor() {
                override fun onStartActivity(intent: android.content.Intent) = answer.takeIf { intent.action in setOf(android.content.Intent.ACTION_CHOOSER, android.content.Intent.ACTION_GET_CONTENT, android.content.Intent.ACTION_OPEN_DOCUMENT) }
            }
            runner.addMonitor(monitor)
            touch("file")
            until("the chooser") { monitor.hits > 0 }
            runner.removeMonitor(monitor)
        }
        answers("content://${activity.packageName}.files/secret.txt")
        android.os.SystemClock.sleep(500)
        same("\"0\"", asks("'' + document.getElementById('file').files.length"), "a file of this app")
        answers("content://settings/system/ringtone", "content://settings/system/alarm_alert")
        until("the files") { renderer.view.words().any { it.startsWith("says files ") } }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: cookies, and what a page leaves" to {
        shows("says begins")
        press("Cookies")
        shows("a cookie")
        same("\"\"", asks("document.cookie"), "what a script sees")
        asks("localStorage.setItem('a', 'b')")
        press("Forget")
        shows("forgotten")
        press("Cookies")
        shows("no cookie")
        same("null", asks("localStorage.getItem('a')"), "what the page had stored")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: a page that Android has ended comes back" to {
        shows("says begins")
        press("Crash")
        shows("trouble lost")
        until("no web view") { web() == null }
        press("Again")
        shows("First https://drip.test/first")
        until("no trouble") { renderer.view.words().none { it.startsWith("trouble") } }
        press("Send")
        shows("says got ping")
    },
    "site: the whole screen, and what a page wants" to {
        shows("says begins")
        touch("whole")
        shows("whole")
        press("Smaller")
        until("the page again") { "whole" !in renderer.view.words() }
        asks("navigator.mediaDevices.getUserMedia({ audio: true, video: true }).catch(why => drip.send(why.name)), 1")
        shows("wants https://drip.test/ true true")
        shows("says NotAllowedError")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "tells: direct boot notices restore without secrets" to {
        if (Build.VERSION.SDK_INT >= 33) {
            runner.uiAutomation.grantRuntimePermission("drip.demo", "android.permission.POST_NOTIFICATIONS")
        }
        val base = activity.applicationContext
        val de = base.createDeviceProtectedStorageContext()
        val dePrefs = de.getSharedPreferences(NoticesBoot.PREFS, Context.MODE_PRIVATE)
        val wipedPrefs = de.getSharedPreferences(NoticesBoot.WIPED_PREFS, Context.MODE_PRIVATE)
        dePrefs.edit().clear().commit()
        wipedPrefs.edit().clear().commit()
        try {
            // Manifest declares NoticesBoot as directBootAware.
            val receiverInfo = base.packageManager.getReceiverInfo(ComponentName(base, NoticesBoot::class.java), 0)
            check(receiverInfo.directBootAware) { "NoticesBoot must be directBootAware" }

            press("Direct")
            notice("direct", "Morning alarm")
            press("Direct secret")
            notice("direct-secret", "Private note")
            press("Direct public")
            notice("direct-public", "Public header")

            // Wait for apart: true Os.tell writes to commit to DE SharedPreferences.
            until("DE direct-boot notices saved") {
                dePrefs.contains("direct") && dePrefs.contains("direct-public")
            }
            // Secret-only notice (on_lock_screen = false) is NEVER stored in DE storage.
            same(false, dePrefs.contains("direct-secret"), "secret-only notice must not be in DE storage")
            // Public + secret notice stores only public fields and NEVER stores the secret text.
            val rawAll = dePrefs.all.values.joinToString("\n")
            check("top-secret-pin" !in rawAll) { "secret leaked to DE storage: $rawAll" }
            check("never-in-de" !in rawAll) { "secret leaked to DE storage: $rawAll" }

            // Also seed an expired entry to verify expiration pruning on Direct Boot.
            dePrefs.edit().putString(
                "expired",
                JSONObject().put("v", 1).put("name", "expired").put("news", "1").put("channel_id", "lessons")
                    .put("channel_title", "Lessons").put("loudness", 1).put("title", "Old")
                    .put("ends_at", System.currentTimeMillis() - 60_000L).toString(),
            ).commit()

            // Simulate reboot clearing active notifications, then LOCKED_BOOT_COMPLETED with CE storage locked.
            notices.cancelAll()
            until("cleared") { notices.activeNotifications.isEmpty() }

            var unlocked = false
            val ceHits = AtomicInteger()
            val lockedContext = object : ContextWrapper(base) {
                override fun getFilesDir(): File { ceHits.incrementAndGet(); throw IllegalStateException("CE locked") }
                override fun getNoBackupFilesDir(): File { ceHits.incrementAndGet(); throw IllegalStateException("CE locked") }
                override fun getSharedPreferences(name: String, mode: Int): SharedPreferences {
                    ceHits.incrementAndGet()
                    throw IllegalStateException("CE locked")
                }
            }

            NoticesBoot.handle(lockedContext, Intent(Intent.ACTION_LOCKED_BOOT_COMPLETED), unlocked = { unlocked })
            same(0, ceHits.get(), "NoticesBoot must never touch CE storage while locked")
            same(false, dePrefs.contains("expired"), "expired direct-boot notice must be pruned")

            val restoredDirect = notice("direct", "Morning alarm")
            same("Time to rise", restoredDirect.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString(), "restored body")
            check(restoredDirect.flags and Notification.FLAG_ONGOING_EVENT != 0) { "ongoing preserved" }
            val restoredPublic = notice("direct-public", "Public header")
            same("Public body", restoredPublic.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString(), "restored public body without secret")
            check(notices.activeNotifications.none { it.tag == "direct-secret" || it.tag == "expired" }) {
                "secret-only or expired notice must not be restored"
            }

            // Simulate user swiping away `direct-public` while still locked: queues wipe in DE storage, never touches CE.
            notices.cancel("direct-public", 1)
            NoticesBoot.handle(
                lockedContext,
                Intent(NoticesBoot.ACTION_DIRECT_WIPED).putExtra("notice", "direct-public").putExtra("news", "1"),
                unlocked = { unlocked },
            )
            same(0, ceHits.get(), "wipe while locked must not touch CE storage")
            same(false, dePrefs.contains("direct-public"), "wiped notice removed from DE storage")
            same("1", wipedPrefs.getString("direct-public", null), "wipe queued for unlock")

            // A second LOCKED_BOOT_COMPLETED must NOT bring back the wiped notice.
            NoticesBoot.handle(lockedContext, Intent(Intent.ACTION_LOCKED_BOOT_COMPLETED), unlocked = { unlocked })
            check(notices.activeNotifications.none { it.tag == "direct-public" }) { "wiped notice must stay gone" }

            // Now unlock: USER_UNLOCKED flushes pending wipes and resumes seamlessly.
            unlocked = true
            NoticesBoot.handle(base, Intent(Intent.ACTION_USER_UNLOCKED), unlocked = { unlocked })
            same(false, wipedPrefs.contains("direct-public"), "pending wipe flushed after unlock")
            press("What")
            shows("there direct: Morning alarm, Time to rise")
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            notices.cancelAll()
            dePrefs.edit().clear().commit()
            wipedPrefs.edit().clear().commit()
        }
    },
    "browse: Os.kept lists live objects by class and owner" to {
        shows("line onMessage hello from /first")
        val app = activity.engine.plugins!!.app
        val rooms = Rooms.of(app)
        // Keep one object in the app/events room and one in an active Os.hear room alongside the mounted Place view.
        press("Keep")
        until("the kept rect") { "box" in rooms.names.keys }
        val hearId = 999_999L
        app.begins(hearId)
        val runs = Value.Hears(Listener("java.lang.Runnable", emptyList(), emptyList(), "", listOf(Reply("run()", emptyList(), listOf(Value.Words("yes")), null, 0, null))))
        OsAnswer(app).hear(
            drip.plugin.Tries(hearId, app, "os.Os.hear", false, drip.plugin.Kinds.list(ValueKind)),
            listOf(Value.Kept(Keep("pending", runs, false))),
            false,
            emptyList(),
        )
        until("the hear object") { "pending" in rooms.names.keys }

        press("Kept")
        until("the kept listing") { renderer.view.words().any { it.startsWith("kept ") && "box:android.graphics.Rect:app" in it } }
        val line = renderer.view.words().first { it.startsWith("kept ") }
        check("box:android.graphics.Rect:app" in line) { line }
        check("page:android.webkit.WebView:view:" in line) { line }
        check("ports:[Landroid.webkit.WebMessagePort;:view:" in line) { line }
        check("pending:" in line && ":hear:" in line) { line }

        // Direct Rooms.kept() matches the exact entries.
        val snapshot = main { rooms.kept() }
        check(Kept("box", "android.graphics.Rect", "app") in snapshot) { "$snapshot" }
        check(snapshot.any { it.name == "page" && it.type == "android.webkit.WebView" && it.owner.startsWith("view:") }) { "$snapshot" }
        check(snapshot.any { it.name == "pending" && it.owner.startsWith("hear:") }) { "$snapshot" }

        // Cancelling the Os.hear call drops its kept object immediately.
        app.cancelled(hearId)
        until("the hear object to drop") { rooms.kept().none { it.name == "pending" } }
        press("Kept")
        until("pending gone from UI") { renderer.view.words().any { it.startsWith("kept ") && "pending:" !in it } }

        // Unmounting the Place view drops all objects owned by that view while keeping app-owned ones.
        press("Toggle")
        until("no web view") { web() == null }
        press("Kept")
        until("view objects gone from UI") { renderer.view.words().any { it == "kept box:android.graphics.Rect:app" } }
        same(listOf(Kept("box", "android.graphics.Rect", "app")), main { rooms.kept() }, "only app object remains")

        // Dropping the app-owned object leaves none.
        press("Drop")
        press("Kept")
        until("no kept objects") { renderer.view.words().any { it == "kept none" } }
        same(emptyList<Kept>(), main { rooms.kept() }, "all kept objects dropped")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "site: X-Requested-With allowlist hides app name on Android 9+" to {
        shows("says begins")
        // An app that doesn't allow android.webkit cannot call web_requested_with.
        val deniedApp = drip.plugin.App(activity.applicationContext).apply {
            names = drip.plugin.AndroidNames(emptyList(), emptyList(), emptyList())
        }
        val deniedRoom = Rooms.of(deniedApp).events
        val deniedWhy = runCatching {
            main { deniedRoom.work(make("web_requested_with", Value.Nothing, Value.Many(emptyList()))) }
        }.exceptionOrNull()?.let(deniedRoom::why).orEmpty()
        check("the app doesn't allow `android.webkit.WebSettings`" in deniedWhy) { deniedWhy }

        // Spin up a local loopback HTTP server to inspect the actual X-Requested-With header sent by WebView.
        val seen = java.util.concurrent.ConcurrentHashMap<String, String>()
        val errors = java.util.concurrent.CopyOnWriteArrayList<String>()
        val server = java.net.ServerSocket(0, 8, java.net.InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)))
        val port = server.localPort
        val serving = java.util.concurrent.atomic.AtomicBoolean(true)
        val thread = Thread {
            while (serving.get()) {
                val sock = try { server.accept() } catch (_: java.io.IOException) { break }
                try {
                    sock.use { s ->
                        val reader = s.getInputStream().bufferedReader()
                        val first = reader.readLine() ?: return@use
                        val path = first.split(' ').getOrNull(1) ?: "/"
                        var header = "<absent>"
                        while (true) {
                            val h = reader.readLine() ?: break
                            if (h.isEmpty()) break
                            if (h.startsWith("x-requested-with:", ignoreCase = true)) {
                                header = h.substringAfter(':').trim()
                            }
                        }
                        seen[path] = header
                        val body = "<title>Ok</title>"
                        val reply = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n$body"
                        s.getOutputStream().write(reply.toByteArray())
                        s.getOutputStream().flush()
                    }
                } catch (_: java.io.IOException) {
                }
            }
        }.apply { isDaemon = true; start() }

        val room = room()
        val makeWv = Value.Kept(Keep("req_test", make("android.webkit.WebView.new(android.content.Context)", Value.Here), true))
        val wv = Value.Kept(Keep("req_test", Value.Nothing, false))
        val settings = call(wv, "android.webkit.WebView.getSettings()")
        var attached: WebView? = null
        try {
            attached = main {
                (room.work(makeWv) as WebView).also { view ->
                    view.webViewClient = object : android.webkit.WebViewClient() {
                        override fun onReceivedError(
                            v: WebView,
                            req: android.webkit.WebResourceRequest,
                            err: android.webkit.WebResourceError,
                        ) {
                            errors += "${req.url} -> ${err.errorCode} ${err.description}"
                        }
                    }
                    (activity.window.decorView as ViewGroup).addView(view, ViewGroup.LayoutParams(10, 10))
                }
            }
            val shown = shownView(attached)
            // Helper to read back the allowlist from Chromium WebView's boundary interface.
            fun currentAllowList(): Set<String>? = main {
                runCatching {
                    val loader = WebView.getWebViewClassLoader()
                    fun ask(whom: Any?, type: String, name: String, vararg inputs: Any): Any? {
                        val method = loader.loadClass("org.chromium.support_lib_boundary.${type}BoundaryInterface")
                            .methods.first { it.name == name }
                        return (whom as java.lang.reflect.InvocationHandler).invoke(whom, method, inputs)
                    }
                    val factory = loader.loadClass("org.chromium.support_lib_glue.SupportLibReflectionUtil")
                        .getDeclaredMethod("createWebViewProviderFactory").invoke(null)
                    val converter = ask(factory, "WebViewProviderFactory", "getWebkitToCompatConverter")
                    val more = ask(converter, "WebkitToCompatConverter", "convertSettings", shown.settings)
                    @Suppress("UNCHECKED_CAST")
                    (ask(more, "WebSettings", "getRequestedWithHeaderOriginAllowList") as? Set<String>)
                }.getOrNull()
            }

            // Empty allowlist: sets WebSettings allowlist to empty and hides X-Requested-With when enforced by WebView.
            val supported = main { room.work(make("web_requested_with", settings, Value.Many(emptyList()))) } as Boolean
            if (supported) {
                same(emptySet<String>(), currentAllowList(), "empty allowlist stored in WebSettings")
                main { room.work(call(wv, "android.webkit.WebView.loadUrl(java.lang.String)", Value.Words("http://127.0.0.1:$port/hidden"))) }
                until("hidden request (errors=$errors)") { seen.containsKey("/hidden") }

                // Setting an explicit allowlist stores the origins in WebSettings.
                val origin = "http://127.0.0.1:$port"
                val allowedOk = main {
                    room.work(make("web_requested_with", settings, Value.Many(listOf(Value.Words(origin), Value.Words("https://example.com")))))
                } as Boolean
                same(true, allowedOk, "allowlist update")
                same(setOf(origin, "https://example.com"), currentAllowList(), "updated allowlist stored in WebSettings")

                // When the WebView version enforces XRW suppression (Chromium 115+ / Finch enabled), verify allowlisting restores the header.
                if (seen["/hidden"] == "<absent>") {
                    main { room.work(call(wv, "android.webkit.WebView.loadUrl(java.lang.String)", Value.Words("http://127.0.0.1:$port/allowed"))) }
                    until("allowed request (errors=$errors)") { seen.containsKey("/allowed") }
                    same(activity.packageName, seen["/allowed"], "X-Requested-With sent for allowlisted origin")
                }

                // Invalid origin rule returns false safely instead of throwing.
                val badOk = main {
                    room.work(make("web_requested_with", settings, Value.Many(listOf(Value.Words("not a valid origin")))))
                } as Boolean
                same(false, badOk, "invalid origin returns false")
            }
            android.util.Log.i("drip", "web_requested_with supported=$supported hidden=${seen["/hidden"]}")
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            serving.set(false)
            runCatching { server.close() }.let {}
            thread.interrupt()
            main {
                attached?.let { (it.parent as? ViewGroup)?.removeView(it) }
                room.work(call(wv, "android.webkit.WebView.destroy()"))
                room.work(make("drop", Value.Words("req_test")))
            }
        }
    },
)

/** A finger on a part of the page. Android trusts some things only to one. */
private fun World.touch(id: String) {
    // The page may be on its way still, such as after a pull or when a line above it is new.
    fun place() = IntArray(2).also(web()!!::getLocationInWindow).toList()
    var before = main { place() }
    var since = SystemClock.uptimeMillis()
    until("the page to rest") {
        val now = place()
        if (now != before) since = SystemClock.uptimeMillis()
        before = now
        SystemClock.uptimeMillis() - since > 200
    }
    val (x, y) = asks("(() => { const it = document.getElementById('$id'); it.scrollIntoView(); const at = it.getBoundingClientRect(); return (at.x + at.width / 2) + ' ' + (at.y + at.height / 2) })()")
        .trim('"').split(' ').map { it.toFloat() }
    val at = main { place() }
    val scale = main { web()!!.resources.displayMetrics.density }
    tap((at[0] + x * scale).toInt(), (at[1] + y * scale).toInt())
}
