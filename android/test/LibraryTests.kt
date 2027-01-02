package drip.test

import android.app.LocaleManager
import android.os.Build
import android.os.SystemClock
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import drip.demo.DemoActivity
import drip.engine.AppEngine
import drip.engine.Engine
import drip.engine.Languages
import drip.engine.Permissions
import drip.engine.Phone
import drip.engine.Vault
import drip.renderer.BadBytes
import drip.renderer.BoxPart
import drip.renderer.Colours
import drip.renderer.Renderer
import drip.renderer.Screen
import drip.renderer.ScrollPart
import drip.renderer.SelectableTextPart
import drip.renderer.TextPart
import drip.renderer.Texts
import drip.renderer.Tree
import java.io.File
import java.lang.ref.WeakReference
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec

internal fun View.parts(): List<View> =
    listOf(this) + if (this is ViewGroup) (0 until childCount).flatMap { getChildAt(it).parts() } else emptyList()

internal fun View.words() = parts().mapNotNull {
    when (it) {
        is TextPart -> it.lines?.words ?: ""
        is SelectableTextPart -> it.lines?.words ?: ""
        else -> null
    }
}

/** A row as its texts, and where it is seen: top and bottom in the window. */
private class Row(val title: String, val count: String, val top: Int, val bottom: Int) {
    val number get() = title.split(" ")[1].toInt()
}

private fun World.rows(): List<Row> = main {
    val list = renderer.view.parts().filterIsInstance<ScrollPart>().single()
    val start = IntArray(2).also(list::getLocationInWindow)[1]
    List(list.childCount) {
        val row = list.getChildAt(it)
        val (title, count) = row.words()
        val top = start + row.top - list.scrollY
        Row(title, count, top, top + row.height)
    }.sortedBy { it.top }
}

private fun World.row(number: Int) = rows().single { it.number == number }
private fun World.tap(row: Row) = tap(500, (row.top + row.bottom) / 2)
internal fun World.texts() = main { renderer.view.words() }

private fun direct(vararg bytes: Byte): ByteBuffer = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }

private inline fun <reified T : Throwable> thrown(work: () -> Unit): T {
    try {
        work()
    } catch (error: Throwable) {
        return error as? T ?: throw error
    }
    throw Wrong("nothing was thrown")
}

/** An app that does nothing. */
private object Nothing : Phone {
    override fun present(changes: ByteBuffer) {}
    override fun measure(questions: ByteBuffer): ByteBuffer = throw Wrong("nothing has to be measured")
    override fun trouble(what: String) {}
    override fun ended() {}
    override fun failed(why: Throwable) {}
}

/** Notes how the engine ended. */
private class Notes : Phone by Nothing {
    val ends = java.util.concurrent.LinkedBlockingQueue<String>()
    override fun ended() = ends.put("ended")
    override fun failed(why: Throwable) = ends.put("${why.message}")
    fun next(ms: Long = 5000) = ends.poll(ms, java.util.concurrent.TimeUnit.MILLISECONDS)
}

/** The last things that went to the engine and came from it, for the message of a test. */
private class Sent {
    private val began = SystemClock.uptimeMillis()
    private val log = java.util.concurrent.ConcurrentLinkedDeque<String>()

    init {
        DemoActivity.watch = { what, bytes ->
            val own = bytes.duplicate().order(ByteOrder.LITTLE_ENDIAN)
            if (what == "block") note("block of ${own.remaining()} bytes") else if (own.get(0).toInt() == 4) note("scrolled ${own.getInt(9)}")
        }
    }

    fun now() = SystemClock.uptimeMillis() - began

    private fun note(what: String) {
        log += "${now()} $what"
        while (log.size > 24) log.poll()
    }

    override fun toString() = log.joinToString(", ")
}

private fun World.module(app: String) = activity.assets.open(app).use { it.readBytes() }

/** An empty folder. */
private fun World.scratch() = File(activity.cacheDir, "scratch").apply {
    deleteRecursively()
    mkdirs()
}

/** These run `demo.drip` as an app does, with the engine in Rust, or look at the library alone. */
val libraryTests: List<Pair<String, World.() -> Unit>> = listOf(
    "languages: the app gets the one that the user can read" to {
        fun best(wants: String, vararg of: String) = Languages.best(wants.split(",").map(Locale::forLanguageTag), of.toList())
        same("hi", best("hi-IN,en-IN", "en", "hi"))
        same("en", best("fr-FR,en-GB", "de", "en"), "the second language of the phone")
        same("de", best("fr-FR", "de", "en"), "none of them")
        same("pt-BR", best("pt-PT", "en", "pt-BR"), "another region")
        same("pt-PT", best("pt-PT", "en", "pt-BR", "pt-PT"), "the own region")
        same("zh-Hant", best("zh-TW", "en", "zh-Hans", "zh-Hant"), "the letters")
        same("en", best("zh-TW", "en", "zh-Hans"), "other letters")
        same("he", best("iw-IL", "en", "he"), "an old name")
    },

    "languages: the table says how the phone writes" to {
        fun table(language: String, phone: String, hours24: Boolean = true) = Languages.table(language, Locale.forLanguageTag(phone), hours24)
        val en = table("en", "en-US", hours24 = false)
        same(59, en.size)
        same(listOf("en", "0123456789", ".", ",", "331", "-", "0%", "h:mm a", "MMM d, y", "MMMM d, y"), en.take(10).map { it.replace('\u202f', ' ') })
        same(listOf("AM", "PM", "7", "Jan"), en.subList(10, 14))
        same(listOf("Dec", "January"), en.subList(24, 26))
        same(listOf("December", "Monday", "Tuesday"), en.subList(36, 39))
        same(listOf("Sunday", "MMMM y", "M", "T", "W", "T", "F", "S", "S"), en.subList(43, 52))
        same(listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"), en.drop(52))
        // The language of the app, as the region of the phone writes it.
        val india = table("en", "hi-IN")
        same(listOf("321", "HH:mm", "d MMM y", "7"), listOf(4, 7, 8, 12).map(india::get))
        same(listOf(",", ".", "0\u00a0%", "1"), table("de", "de-DE").let { listOf(2, 3, 6, 12).map(it::get) })
        // Before Android 11, ICU's DecimalFormat puts a grouping sign in 1234 for Spanish too.
        same(if (Build.VERSION.SDK_INT >= 30) "332" else "331", table("es", "es-ES")[4], "1234, but 12.345")
        same("٠١٢٣٤٥٦٧٨٩", table("ar", "ar-EG")[1])
        same("3", table("en", "en-US-u-fw-wed")[12], "the setting of Android 14")
        // Every language of the phone, with its own calendar.
        for (locale in android.icu.util.ULocale.getAvailableLocales()) {
            val all = table(locale.toLanguageTag(), locale.toLanguageTag())
            check(all.size == 59 && all[1].codePointCount(0, all[1].length) == 10 && all[4].length == 3 && all[12].toInt() in 1..7 && all.drop(13).none { it.isEmpty() }) { "$all" }
        }
    },

    "languages: the time zone has each change" to {
        val now = Instant.parse("2026-12-24T00:00:00Z")
        same(listOf(19_800_000L), Languages.zone(ZoneId.of("Asia/Kolkata"), now))
        same(listOf(0L), Languages.zone(ZoneId.of("UTC"), now))
        val berlin = Languages.zone(ZoneId.of("Europe/Berlin"), now)
        same(3_600_000L, berlin[0])
        same(7_200_000L, berlin[berlin.indexOf(1_774_746_000_000) + 1], "the summer of 2026")
        same(true, berlin.size % 2 == 1 && berlin.filterIndexed { at, _ -> at % 2 == 1 }.zipWithNext().all { (a, b) -> a < b })
        same(true, Instant.ofEpochMilli(berlin[berlin.size - 2]) in now.plusSeconds(9 * 31_536_000)..now.plusSeconds(3653 * 86_400))
    },

    "languages: before Android 13 the app keeps the pick" to {
        val context = runner.targetContext
        val of = listOf("en", "ar")
        fun first(languages: Languages, pick: String) = (languages.asked("Phone.language", listOf(pick, of))!!)[0]
        val old = Languages(context, keeps = true)
        same(null, old.mirrored)
        same("en", first(old, ""))
        same("ar", first(old, "ar"))
        same(true, old.mirrored, "the phone reads from the left")
        // The next start knows it before anybody asks, and the one after it doesn't, because the app may not ask any more.
        same(true, Languages(context, keeps = true).mirrored)
        same(null, Languages(context, keeps = true).mirrored)
        same("ar", first(Languages(context, keeps = true), ""))
        if (Build.VERSION.SDK_INT >= 33) {
            // The phone got a newer Android.
            same("ar", first(Languages(context), ""))
            same("ar", context.getSystemService(LocaleManager::class.java).applicationLocales.toLanguageTags())
            same(false, context.getSharedPreferences("drip", 0).contains("language"))
        }
        same(null, old.asked("Clock.now", emptyList()))
    },

    "demo: an edit shows at once and keeps what is there" to {
        fun edit(name: String) = activity.engine.edit(runner.context.assets.open(name).use { it.readBytes() })
        write("Ada", "Your name")
        press("Row 2")
        shows("1 tap")
        val began = SystemClock.uptimeMillis()
        edit("edited")
        shows("Many rows")
        android.util.Log.i("drip", "the edit was there after ${SystemClock.uptimeMillis() - began} ms")
        shows("Hello, Ada")
        press("Row 2")
        shows("11 taps")
        // The keyboard goes on with the field.
        type("m")
        shows("Hello, Adam")
        edit("again")
        shows("Rows and more")
        press("Row 2")
        shows("12 taps")
        same(emptyList<String>(), DemoActivity.troubles.toList())
        // Damage changes nothing.
        activity.engine.edit(byteArrayOf(1, 2, 3))
        until("the trouble") { DemoActivity.troubles.any { "refused" in it } }
        press("Row 2")
        shows("13 taps")
    },

    "demo: a tap changes one row" to {
        tap(row(3))
        until("the first tap") { "1 tap" in renderer.view.words() }
        same("1 tap", row(3).count)
        tap(row(3))
        until("the second tap") { "2 taps" in renderer.view.words() }
        same(1, rows().count { it.count != "not yet" }, "rows that changed")
    },

    "demo: only rows near the screen exist, without a hole" to {
        val sent = Sent()
        val height = main { renderer.view.height }
        same(1, rows().first().number)
        var last = 0
        repeat(6) {
            down(500, 1900)
            move(500, 1900, 500, 700, steps = 6, rest = false)
            up(500, 700)
            Thread.sleep(700)
            val rows = rows()
            check(rows.size < 80) { "${rows.size} rows" }
            check(rows.first().number > last || last < 40) { "still at ${rows.first().number}" }
            last = rows.first().number
            rows.zipWithNext { a, b ->
                same(a.number + 1, b.number, "the next row")
                check(b.top - a.bottom in 1..60) { "${b.top - a.bottom} pixels between ${a.number} and ${b.number}" }
            }.let {}
            check(rows.last().bottom >= height - 200) {
                val at = main { renderer.view.parts().filterIsInstance<ScrollPart>().single().scrollY }
                "the last row ends at ${rows.last().bottom} of $height. The page is at $at with the rows ${rows.first().number} to ${rows.last().number}. Before: $sent"
            }
        }
        check(last > 40) { "only came to row $last" }
        // A tap finds the right one far down, too. During a fling it would only stop it.
        // It looks still a while before the end of its motion, and that has to be enough for a tap.
        var before = -1
        var same = 0
        until("the end of the fling") {
            val now = renderer.view.parts().filterIsInstance<ScrollPart>().single().scrollY
            same = if (now == before) same + 1 else 0
            before = now
            same == 5
        }
        val row = rows().first { it.top > 1000 }
        tap(row)
        try {
            until("the tap") { "1 tap" in renderer.view.words() }
        } catch (late: Wrong) {
            throw Wrong("${late.message} Row ${row.number} was from ${row.top} to ${row.bottom}, and is now at ${rows().firstOrNull { it.number == row.number }?.top}. Before: $sent")
        }
        same("1 tap", row(row.number).count)
    },

    "demo: no frame of a fling has a hole" to {
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        val sent = Sent()
        fun now() = sent.now()
        var frames = 0
        var holes = 0
        var since = 0L
        var longest = 0L
        var worst = 0
        var story = ""
        val watcher = android.view.ViewTreeObserver.OnPreDrawListener {
            var top = Int.MAX_VALUE
            var bottom = 0
            for (i in 0 until list.childCount) list.getChildAt(i).let {
                top = minOf(top, it.top)
                bottom = maxOf(bottom, it.bottom)
            }
            // Between two rows and at both ends there is space that is meant.
            val hole = maxOf(top - list.scrollY, list.scrollY + list.height - bottom) - 60
            frames++
            if (hole > 0) {
                holes++
                if (since == 0L) since = now()
                longest = maxOf(longest, now() - since)
                if (hole > worst) {
                    worst = hole
                    story = "at ${now()} the page is at ${list.scrollY}, ${list.height} tall, and has ${list.childCount} rows from $top to $bottom. Before: $sent"
                }
            } else {
                since = 0
            }
            true
        }
        main { renderer.view.viewTreeObserver.addOnPreDrawListener(watcher) }
        for (way in listOf(1, 1, 1, -1, -1)) {
            val (from, to) = if (way > 0) 1900 to 700 else 900 to 2100
            down(500, from)
            move(500, from, 500, to, steps = 6, rest = false)
            up(500, to)
            Thread.sleep(900)
        }
        main { renderer.view.viewTreeObserver.removeOnPreDrawListener(watcher) }
        android.util.Log.i("drip", "fling: $frames frames, $holes with a hole, the largest $worst pixels, the longest $longest ms")
        // The emulator itself stands still now and then, for longer than any rows ahead can cover. Before the list was ready for that, up to
        // every sixth frame had one.
        check(holes * 20 <= frames && longest < 500) { "$holes of $frames frames have a hole, for up to $longest ms and $worst pixels. $story" }
        until("the end of the fling") { !list.hasHole() }
    },

    "demo: a tapped row is still tapped when it comes back" to {
        tap(row(2))
        until("the tap") { "1 tap" in renderer.view.words() }
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        for (place in listOf(400_000, 0)) {
            main { list.scrollTo(0, place) }
            until("the rows at $place") { list.childCount > 0 && (place > 0) != ("Row 1" in list.words()) }
        }
        same("1 tap", row(2).count)
    },

    "demo: typing says hello, and enter ends it" to {
        val field = main { renderer.view.parts().filterIsInstance<EditText>().single() }
        val at = main { IntArray(2).also(field::getLocationInWindow) }
        tap(at[0] + 50, at[1] + 20)
        until("the focus") { field.hasFocus() }
        type("ada")
        until("hello") { "Hello, ada" in renderer.view.words() }
        same("ada", main { field.text.toString() })
        key(KeyEvent.KEYCODE_ENTER)
        until("the end of typing") { !field.hasFocus() }
        same("ada", main { field.text.toString() })
    },

    "demo: another width moves everything" to {
        val before = main { renderer.view.width }
        turn(true)
        until("the wide window") { renderer.view.width > before && renderer.view.parts().filterIsInstance<BoxPart>().any { it.width > before } }
        check("Row 1" in texts()) { "${texts()}" }
        turn(false)
        until("the first window") { renderer.view.width == before && renderer.view.parts().all { it is ViewGroup || it.width <= before } }
    },

    "demo: back ends the app" to {
        key(KeyEvent.KEYCODE_BACK)
        until("the end") { finishing }
    },

    "demo: a new activity goes on where the last one was" to {
        tap(row(3))
        until("the tap") { "1 tap" in renderer.view.words() }
        fun field() = renderer.view.parts().filterIsInstance<EditText>().single()
        val at = main { IntArray(2).also(field()::getLocationInWindow) }
        tap(at[0] + 50, at[1] + 20)
        until("the focus") { field().hasFocus() }
        // With it the window is lower than the new one, which begins without a keyboard.
        until("the keyboard") { keyboardOpen() }
        type("ada")
        until("hello") { "Hello, ada" in renderer.view.words() }
        fun list() = renderer.view.parts().filterIsInstance<ScrollPart>().single()
        main { list().scrollTo(0, 90_000) }
        until("the rows down there") { list().childCount > 0 && "Row 1" !in list().words() }
        settle()
        val before = rows().map { listOf(it.title, it.top, it.bottom) }
        // Rows that were taller than the guess have moved it a little.
        val place = main { list().scrollY }
        val old = activity
        recreate()
        check(old !== activity && main { old.isDestroyed }) { "the activity is the same" }
        try {
            // Rows above the viewport may be measured on the new window, shifting `scrollY` to keep visible rows in place.
            until("the rows") { list().scrollY > 0 && list().childCount > 0 }
        } catch (late: Wrong) {
            throw Wrong("${late.message} The page was at $place, and is at ${main { list().scrollY }} with the rows ${rows().map { it.number }}")
        }
        // The keyboard comes back with the field, and with it the same rows.
        until("the focus") { field().hasFocus() && field().text.toString() == "ada" }
        until("the keyboard again") { keyboardOpen() }
        settle()
        val after = rows().map { listOf(it.title, it.top, it.bottom) }
        // Rows that can be seen, also above the keyboard.
        val seen = before.filter { (_, top, bottom) -> bottom as Int > 600 && (top as Int) < 1200 }
        check(seen.size > 2 && after.containsAll(seen)) { "$before\n$after" }
        type("!")
        until("hello") { "Hello, ada!" in renderer.view.words() }
        main { list().scrollTo(0, 0) }
        until("the first rows") { "Row 3" in list().words() }
        same("1 tap", row(3).count)
        // The first activity has let go of the engine and of Android's back.
        // The keyboard takes the first one.
        key(KeyEvent.KEYCODE_BACK)
        until("the end of the keyboard") { !keyboardOpen() }
        // Android goes on taking it until the keyboard has moved out, whatever the app is.
        SystemClock.sleep(1000)
        same(false, finishing, "the end, too early")
        key(KeyEvent.KEYCODE_BACK)
        until("the end") { finishing }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "library: Kotlin and Rust from two builds don't run together" to {
        val app = drip.plugin.App(runner.targetContext)
        val real = drip.app.Plugins(app).made
        same(true, Regex("drip native [0-9a-f]{64}").matches(real), real)
        fun ends(name: String): String? {
            val plugins = object : drip.plugin.Plugins(app) {
                override val made = name
                override val views = emptyMap<String, (drip.plugin.App, drip.plugin.Caller) -> drip.plugin.Shown>()
                override fun asked(call: Long, effect: String, inputs: drip.plugin.Slots) = false
            }
            val notes = Notes()
            val folder = scratch()
            val engine = Engine(folder, folder, folder, plugins)
            engine.start(module("demo"), notes)
            // One that is refused ends by itself. After `close` nobody would look at it.
            val refused = notes.next(500)
            engine.close()
            return refused ?: notes.next()
        }
        same("ended", ends(real))
        same(true, "two runs of `drip native`" in ends(real.dropLast(1) + "x")!!, "what the developer reads")
    },

    "library: whoever has the engine last hears how it ends" to {
        val (one, two, three) = List(3) { Notes() }
        val engine = Engine(scratch())
        engine.start(module("demo"), one)
        engine.attach(two)
        engine.close()
        same("ended", two.next())
        engine.attach(three)
        same("ended", three.next())
        val bad = Engine(scratch())
        bad.start(byteArrayOf(1, 2, 3), one)
        check("the module is refused" in one.next()!!) { "no failure" }
        bad.attach(two)
        check("the module is refused" in two.next()!!) { "no failure" }
        same(0, one.ends.size + two.ends.size + three.ends.size, "more ends")
    },

    "library: each one that leaves hears of the end, also when the next one leaves at once" to {
        val (one, two) = List(2) { Notes() }
        val engine = Engine(scratch())
        engine.start(module("demo"), one)
        // The engine still opens its files, so it hears of all three together.
        engine.leave(one)
        if (engine.show(two)) engine.leave(two) else two.ended()
        same(listOf("ended", "ended"), listOf(one.next(), two.next()))
        same(0, one.ends.size + two.ends.size, "more ends")
    },

    "library: a job that an engine never began goes to the next one, once" to {
        val module = module("jobs")
        val folder = scratch()
        for ((broken, end) in listOf(1 to "Count null", 9 to "Count the app was closed")) {
            val ends = LinkedBlockingQueue<String>()
            val made = AtomicInteger()
            val app = AppEngine({ Engine(folder) }) { engine, phone ->
                engine.start(if (made.incrementAndGet() <= broken) byteArrayOf(1, 2, 3) else module, phone)
            }
            app.job("jobs.Count", 20_000) { ends += "Count $it" }
            same(end, ends.poll(20, TimeUnit.SECONDS))
            same(null, ends.poll(300, TimeUnit.MILLISECONDS), "a second end")
            same(2, made.get(), "engines")
        }
    },

    "library: a renderer that is closed leaves nothing behind" to {
        fun threads() = Thread.getAllStackTraces().keys.count { it.name == "drip pictures" }
        val before = threads()
        // The activity stays, as with a `FailedPage`.
        val gone = main {
            val renderer = Renderer(activity, emptyMap()) {}
            renderer.open()
            // The thread begins with the first picture.
            val screen = Renderer::class.java.getDeclaredField("screen").apply { isAccessible = true }.get(renderer) as Screen
            screen.pictures.get("nothing.png", 10) {}
            renderer.close()
            activity.setContentView(View(activity))
            WeakReference(renderer)
        }
        until("the end of the thread") { threads() <= before }
        until("the end of the renderer") {
            Runtime.getRuntime().gc()
            gone.get() == null
        }
    },

    "library: a mistake is an exception, and a closed engine does nothing" to {
        val module = module("demo")
        val engine = Engine(scratch())
        val heap = thrown<IllegalStateException> { engine.deliver(ByteBuffer.wrap(byteArrayOf(8))) }
        check("not a direct buffer" in heap.message!!) { "${heap.message}" }
        engine.deliver(direct(1, 2))
        val event = thrown<IllegalStateException> { engine.work(module, Nothing) }
        check("an event with a mistake" in event.message!!) { "${event.message}" }
        engine.close()
        engine.close()
        engine.deliver(direct(8))
        engine.answer(1, emptyList())
        engine.work(module, Nothing)
        val bad = Engine(scratch())
        val refused = thrown<IllegalStateException> { bad.work(byteArrayOf(1, 2, 3), Nothing) }
        check("the module is refused" in refused.message!!) { "${refused.message}" }
        bad.close()
    },

    "library: what Kotlin throws comes out again" to {
        // The window of a phone, 1000 x 2000.
        val window = ByteBuffer.allocateDirect(48).order(ByteOrder.LITTLE_ENDIAN)
        window.put(9).putInt(1000).putInt(2000).putFloat(2f).putFloat(1f).putInt(40, 1000).position(44).flip()
        for (bad in listOf("measure", "present", "answer")) {
            val engine = Engine(scratch())
            engine.deliver(window)
            val phone = object : Phone by Nothing {
                override fun present(changes: ByteBuffer) = throw BadBytes(7, "present")
                override fun measure(questions: ByteBuffer): ByteBuffer {
                    if (bad == "measure") throw BadBytes(5, "measure")
                    val count = questions.order(ByteOrder.LITTLE_ENDIAN).getInt()
                    // Too few bytes for the last question must not be read.
                    val answers = ByteBuffer.allocateDirect(16 * count - if (bad == "answer") 1 else 0)
                    while (answers.remaining() >= 4) answers.order(ByteOrder.LITTLE_ENDIAN).putInt(10)
                    return answers.apply { flip() }
                }
            }
            val error = thrown<Throwable> { engine.work(module("demo"), phone) }
            when (bad) {
                "answer" -> check(error is IllegalStateException && "an answer of measure" in error.message!!) { "$error" }
                else -> same(bad, (error as BadBytes).why)
            }
            engine.close()
        }
    },

    "library: the phone's vault opens what it sealed, and nothing else" to {
        val file = File(scratch(), "vault")
        val vault = Vault(file)
        fun bytes(of: ByteBuffer?) = of?.let { ByteArray(it.remaining()).also { bytes -> it.duplicate().get(bytes) } }
        fun value(of: ByteBuffer?) = bytes(of)?.let { check(it.last() == 1.toByte()) { "no value" }; it.decodeToString(0, it.size - 1) }
        fun sealed(text: String) = vault.seal(direct(*text.encodeToByteArray()))!!
        val (one, two) = sealed("secret") to sealed("secret")
        check(!bytes(one)!!.contentEquals(bytes(two)!!)) { "equal values look the same" }
        check("secret" !in bytes(one)!!.toString(Charsets.ISO_8859_1)) { "it can be read" }
        same("secret", value(vault.open(one.duplicate())))
        same("", value(vault.open(sealed(""))))
        // The next start of the app has only the file.
        same("secret", value(Vault(file).open(two.duplicate())))
        val damaged = direct(*bytes(one)!!.also { it[15] = (it[15] + 1).toByte() })
        val gone = listOf<Byte>(0)
        same(gone, bytes(vault.open(damaged))?.toList())
        same(gone, bytes(vault.open(direct(1, 2)))?.toList())
        // The key can't be read now, which says nothing about later.
        val aside = File(file.path + ".aside")
        check(file.renameTo(aside) && file.mkdir()) { "the key can't be moved" }
        val shut = Vault(file)
        same(null, shut.open(two.duplicate()))
        same(null, shut.seal(direct(1)))
        check(file.delete() && aside.renameTo(file)) { "the key can't come back" }
        same("secret", value(shut.open(two.duplicate())))
        // The key is gone, as after a move to another phone.
        check(file.delete()) { "no file" }
        val other = Vault(file)
        same(gone, bytes(other.open(two.duplicate()))?.toList())
        same("new", value(other.open(other.seal(direct(*"new".encodeToByteArray()))!!)))
    },

    "library: two vaults of one app leave each other's key alone" to {
        val folder = scratch()
        val files = listOf("one", "two").map { File(folder, it) }
        val sealed = files.map { Vault(it).seal(direct(*it.name.encodeToByteArray()))!! }
        for ((file, value) in files zip sealed) {
            val opened = Vault(file).open(value)!!
            same("${file.name}\u0001", ByteArray(opened.remaining()).also { opened.get(it) }.decodeToString())
        }
    },

    "library: a vault from before is found, and opens what it sealed" to {
        // As it was: in the backup, and by a key that all of them had together.
        val outer = KeyGenerator.getInstance("AES", "AndroidKeyStore").run {
            val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            init(KeyGenParameterSpec.Builder("drip", purposes).setBlockModes("GCM").setEncryptionPaddings("NoPadding").setKeySize(256).build())
            generateKey()
        }
        fun sealed(key: SecretKey, value: ByteArray) = Cipher.getInstance("AES/GCM/NoPadding").run {
            init(Cipher.ENCRYPT_MODE, key)
            iv + doFinal(value)
        }
        val key = ByteArray(32) { it.toByte() }
        val old = File(scratch(), "old").apply { writeBytes(sealed(outer, key)) }
        val value = sealed(SecretKeySpec(key, "AES"), byteArrayOf(5))
        val file = File(old.parentFile, "vault")
        same(listOf<Byte>(5, 1), Vault(file, old).open(direct(*value))!!.let { listOf(it.get(), it.get()) })
        check(!old.exists() && file.exists()) { "it's where a backup takes it" }
    },

    "library: a permission's name is never the name of a file" to {
        val folder = activity.noBackupFilesDir
        val file = File(folder, "not-a-permission").apply { writeText("of the app") }
        File(folder, "refused").mkdirs()
        val answers = LinkedBlockingQueue<List<Any?>>()
        val permissions = Permissions(drip.plugin.App(activity.applicationContext)) { _, result -> answers += result }
        for (effect in listOf("Permission.state", "Permission.ask")) {
            check(permissions.asked(1, effect, listOf("../not-a-permission"))) { "not asked" }
            // Android knows no such permission, so there is nothing to ask for.
            same(if (effect == "Permission.ask") listOf(true) else listOf(0L), answers.poll(5, TimeUnit.SECONDS))
            check(file.exists()) { "$effect deleted a file of the app" }
        }
        permissions.ended()
        file.delete()
    },

    "library: the renderer refuses what the one for tests in Rust refuses" to {
        val bytes = runner.context.assets.open("verdicts").readBytes()
        val all = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        var count = 0
        var refused = 0
        while (all.hasRemaining()) {
            val blocks = List(all.getInt()) { ByteArray(all.getInt()).also { all.get(it) } }
            val good = all.get().toInt() == 1
            var mistake: BadBytes? = null
            onEngine {
                val tree = Tree(Texts(runner.targetContext, Colours()), setOf("map"))
                for (block in blocks) if (mistake == null) tree.read(ByteBuffer.wrap(block)) { mistake = it }
            }
            check(good == (mistake == null)) {
                "screen $count: Rust finds it ${if (good) "good" else "bad"}, and Kotlin says $mistake. The last block: ${blocks.last().joinToString(" ") { "%02x".format(it) }}"
            }
            count++
            if (!good) refused++
        }
        check(refused > 200 && count - refused > 200) { "$refused of $count were refused" }
    },
)
