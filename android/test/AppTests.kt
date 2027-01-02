package drip.test

import android.accessibilityservice.AccessibilityService
import android.content.ComponentName
import android.content.ContextWrapper
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.TextView
import drip.demo.DemoActivity
import drip.plugin.Word
import drip.renderer.BoxPart
import drip.renderer.Content
import drip.renderer.ScrollPart
import drip.renderer.SelectableTextPart
import drip.renderer.TextPart
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs
import kotlin.math.roundToInt
import org.json.JSONObject
import plugin.background_android.JobsAnswer
import plugin.background_android.Moments
import plugin.background_android.Plans
import plugin.hears.Heard
import plugin.stand_in.Vtop

/** The folder that `tools/android-test` copies from. */
internal fun World.shots() = File(runner.targetContext.getExternalFilesDir(null), "shots").apply { mkdirs() }

/** Writes what the app shows into that folder. */
internal fun World.shot(name: String) {
    settle()
    // With the bars and the keyboard, as a person sees it. They come in with a motion.
    Thread.sleep(400)
    // Android gives none when it is too busy.
    val picture = (1..5).firstNotNullOfOrNull { if (it > 1) Thread.sleep(500); runner.uiAutomation.takeScreenshot() }
    check(picture != null) { "Android gave no picture for $name" }
    File(shots(), "$name.png").outputStream().use { picture!!.compress(Bitmap.CompressFormat.PNG, 100, it) }
}

/** What a screen reader stops at, one line for each, next to the pictures. */
internal fun World.said(name: String): List<String> {
    @Suppress("DEPRECATION") // What replaces `isChecked` needs Android 16.
    val lines = spoken().filter { it.isVisibleToUser }.map { node ->
        val state = listOfNotNull(
            "clickable".takeIf { node.isClickable },
            "scrollable".takeIf { node.isScrollable },
            (if (node.isChecked) "on" else "off").takeIf { node.isCheckable },
            "selected".takeIf { node.isSelected },
            "disabled".takeIf { !node.isEnabled },
            "heading".takeIf { android.os.Build.VERSION.SDK_INT >= 28 && node.isHeading },
            if (android.os.Build.VERSION.SDK_INT >= 30) node.stateDescription?.let { "state=$it" } else null,
            node.hintText?.let { "hint=$it" },
        )
        "${node.className.toString().substringAfterLast('.')} \"${node.contentDescription ?: node.text ?: ""}\" ${state.joinToString(" ")}".trim()
    }
    File(shots(), "$name.txt").writeText(lines.joinToString("\n"))
    return lines
}

/** The part that shows this text. */
internal fun World.showing(text: String): View? = renderer.view.parts().firstOrNull { view ->
    view is TextPart && view.lines?.words == text ||
        view is SelectableTextPart && view.lines?.words == text ||
        view is EditText && (view.hint?.toString() == text || view.text.toString() == text)
}

internal fun World.shows(text: String) = until("\"$text\"") { renderer.view.words().any { text in it } }

/** Whether something above this view would get a finger at this place of the window, such as a page that is still leaving. */
private fun View.isBelowOthers(x: Int, y: Int): Boolean {
    fun catches(view: View): Boolean {
        val at = IntArray(2).also(view::getLocationInWindow)
        if (!view.isShown || x !in at[0] until at[0] + view.width || y !in at[1] until at[1] + view.height) return false
        return view.isClickable || view is ScrollPart || view is ViewGroup && (0 until view.childCount).any { catches(view.getChildAt(it)) }
    }
    val group = parent as? ViewGroup ?: return false
    return (group.indexOfChild(this) + 1 until group.childCount).any { catches(group.getChildAt(it)) } || group.isBelowOthers(x, y)
}

/** Taps the middle of what shows this text. Scrolls there first, and waits until it rests with nothing above it, as a person would. */
internal fun World.press(text: String) {
    until("\"$text\"") { showing(text)?.isShown == true }
    main { showing(text)!!.run { requestRectangleOnScreen(Rect(0, 0, width, height), true) } }
    settle()
    var place = 0 to 0
    var onScreen = 0 to 0
    var since = 0L
    until("\"$text\" to rest") {
        val view = showing(text) ?: return@until false
        val at = IntArray(2).also(view::getLocationInWindow)
        val now = at[0] + view.width / 2 to at[1] + view.height / 2
        val on = IntArray(2).also(view::getLocationOnScreen)
        if (now != place) {
            place = now
            since = SystemClock.uptimeMillis()
        }
        onScreen = on[0] + view.width / 2 to on[1] + view.height / 2
        SystemClock.uptimeMillis() - since >= 100 && !view.isBelowOthers(now.first, now.second)
    }
    tap(onScreen.first, onScreen.second)
}

internal fun World.write(text: String, into: String) {
    press(into)
    until("the focus") { renderer.view.parts().any { it is EditText && it.hasFocus() } }
    type(text)
}

/** Waits for the keyboard's focus on an empty field. A page can be seen a moment before that, and keys that come sooner are lost. */
internal fun World.ready() = until("the focus on an empty field") { renderer.view.parts().any { it is EditText && it.hasFocus() && it.hasWindowFocus() && it.text.isEmpty() } }

/** The closest box around a text that something moves. */
private fun World.box(text: String): View {
    var step = showing(text) ?: throw Wrong("no \"$text\"")
    while (!(step is BoxPart && step.moves)) step = step.parent as? View ?: throw Wrong("nothing moves \"$text\"")
    return step
}

private fun World.turning() = renderer.view.parts().firstOrNull { it is BoxPart && it.rotation != 0f }
internal fun World.unit() = renderer.view.resources.displayMetrics.density

/** Whatever a tap does something to has a name. */
private fun named(lines: List<String>) = check(lines.none { "\"\" clickable" in it }) { "no name:\n${lines.joinToString("\n")}" }

/** No word is broken, however large the letters are. */
private fun World.whole() = main {
    for (part in renderer.view.parts()) {
        val layout = (part as? TextPart)?.lines?.layout ?: continue
        for (line in 0 until layout.lineCount - 1) {
            check(layout.text[layout.getLineEnd(line) - 1].isWhitespace()) { "\"${layout.text}\" is broken in line $line" }
        }
    }
}

/** Where this text begins in the window, on the main thread. */
private fun World.top(text: String): Int = IntArray(2).also { showing(text)?.getLocationInWindow(it) }[1]

/** The pages of the plugin `design`: what is on them, what a screen reader says, and a picture of each. */
private fun World.pages(name: String) {
    shows("Profile")
    shot("$name-1")
    val lines = said("$name-1")
    // A row is one thing, with its name and its value.
    check(lines.any { "\"Programme, B.Tech\"" in it } && lines.any { "\"Courses, 39\" clickable" in it }) { lines.joinToString("\n") }
    // The sign at the end of a row is only for the eye.
    check(lines.none { "›" in it }) { lines.joinToString("\n") }
    named(lines)
    whole()
    press("Courses")
    shows("Course 1")
    shot("$name-2")
    named(said("$name-2"))
    whole()
    key(KeyEvent.KEYCODE_BACK)
    shows("Profile")
    press("Another appearance")
    // Its theme writes a value below its name.
    until("the other appearance") { top("B.Tech") > top("Programme") }
    shot("$name-3")
    whole()
}

/** Goes through the whole kit and leaves a picture of each page. */
private fun World.kit(name: String) {
    shows("The kit")
    shot("$name-1")
    val controls = said("$name-1")
    val states = android.os.Build.VERSION.SDK_INT >= 30
    for (line in listOf(
        "Switch \"Always on\" on disabled", "CheckBox \"I agree to the terms of the library\" clickable on",
        if (states) "SeekBar \"How loud\" state=50%" else "SeekBar \"How loud, 50%\"",
        if (states) "ProgressBar \"Loaded\" state=50%" else "ProgressBar \"Loaded, 50%\"",
    )) check(line in controls) { "no $line in\n${controls.joinToString("\n")}" }
    // In the order of reading, also from right to left.
    val sizes = controls.filter { it.startsWith("RadioButton") }.map { it.split('"')[1] }
    same(listOf("Only small ones", "Small", "Medium", "Large"), sizes)
    named(controls)
    whole()
    press("Save")
    shows("Saved")
    same(1, spoken().count { it.contentDescription == "Saved" && it.liveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE }, "a toast that is said")
    val dark = name.contains("dark")
    if (android.os.Build.VERSION.SDK_INT >= 30) {
        val letters = main { activity.window.insetsController!!.systemBarsAppearance and android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS }
        same(!dark, letters != 0, "dark letters in the phone's bar")
    } else {
        @Suppress("DEPRECATION")
        val letters = main { activity.window.decorView.systemUiVisibility and View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR }
        same(!dark, letters != 0, "dark letters in the phone's bar")
    }
    shot("$name-2")
    // As the phone writes them. The day is the 24th of December 2026.
    for ((part, sign) in listOf("day" to "2026", "time" to ":")) {
        press(main { renderer.view.words().first { sign in it } })
        shows(if (part == "day") "24" else "Minute")
        shot("$name-$part")
        named(said("$name-$part"))
        whole()
        key(KeyEvent.KEYCODE_BACK)
        shows("The kit")
    }
    press("Shapes")
    shows("Good news")
    shot("$name-3")
    val shapes = said("$name-3")
    check(shapes.none { "\"AK\"" in it }) { "the letters of a picture are read" }
    named(shapes)
    whole()
    press("People")
    shows("Alan Turing")
    for (over in listOf("Dialog", "Sheet", "Menu", "More")) {
        val inside = mapOf("Dialog" to "Delete it?", "Sheet" to "A sheet", "Menu" to "Rename", "More" to "Print them").getValue(over)
        press(over)
        shows(inside)
        shot("$name-$over".lowercase())
        val lines = said("$name-$over".lowercase())
        check(lines.none { "\"The kit\"" in it || "Turing" in it }) { "what is behind is read:\n${lines.joinToString("\n")}" }
        named(lines)
        if (over == "More") main {
            // Its button is at the end of the line, so it can't begin where the button does.
            fun place(text: String) = Rect().also { showing(text)!!.getGlobalVisibleRect(it) }
            check(place(inside).top > place(over).bottom && place(inside).run { left >= 0 && right <= renderer.view.width }) { "${place(inside)} ${place(over)}" }
        }
        key(KeyEvent.KEYCODE_BACK)
        until("the end of the $over") { renderer.view.words().none { inside in it } }
    }
    check(said("$name-people").any { "\"Alarms\" clickable" in it }) { "no name for the bell" }
    press("Alan Turing")
    shows("Close")
    press("Close")
    shows("Ada Lovelace")
    same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
}

/** The examples of the docs, as a person uses them. The plugin `stand_in` does their effects. */
val appTests: List<Pair<String, World.() -> Unit>> = listOf(
    "kit: every part, as a person sees it" to { kit("kit") },
    "kit, dark, large: every part, as a person sees it" to { kit("kit-dark-large") },
    "kit, mirrored: every part, as a person sees it" to { kit("kit-mirrored") },

    "pages: the design system" to {
        pages("pages")
        turn(true)
        until("the wide window") { renderer.view.width > renderer.view.height && renderer.view.parts().any { it is BoxPart && it.width > renderer.view.height } }
        shot("pages-wide")
        whole()
        turn(false)
    },
    "pages, dark: the design system" to { pages("pages-dark") },
    "pages, dark, large: the design system" to { pages("pages-dark-large") },
    "pages, mirrored: the design system" to { pages("pages-mirrored") },

    "courses: ten thousand records, of which the list reads those that are seen" to {
        /** The line that says how long it took. */
        fun line(part: String): String {
            var found: String? = null
            until("a line with $part") {
                found = renderer.view.words().firstOrNull { part in it }
                found != null
            }
            return found!!
        }
        // The file of an earlier test may still be there.
        press("Clear")
        line("Cleared in")
        shows("No courses")
        press("Fill")
        val filled = line("Filled in")
        shows("Course 1")
        shows("Teacher 1")
        press("Count")
        val counted = line("10000 courses, 20 found in")
        android.util.Log.i("drip", "courses: $filled, $counted")
        shot("courses")
        press("First")
        shows("Changed")
        press("New")
        shows("Above all")
        restart()
        shows("Above all")
        shows("Changed")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },
    "courses: the stand-in for tests does what SQLite does" to {
        press("Compare")
        shows("The same 150 times")
    },

    "signin: a person signs in with a code" to {
        shows("Sign in to VTOP")
        // `autofocus` opens the keyboard for the first field.
        until("the focus") { renderer.view.parts().any { it is EditText && it.hasFocus() } }
        shot("signin-empty")
        type("23BCE0001")
        write("secret", "Password")
        shot("signin-typed")
        press("Sign in")
        shows("Enter the code from your email")
        ready()
        type("111111")
        press("Sign in")
        shows("That code is wrong")
        shot("signin-code")
        Vtop.code = "111111"
        press("Sign in")
        shows("Signed in as 23BCE0001")
        // The page has no field any more.
        until("the end of the keyboard") { !keyboardOpen() }
        shot("signin-home")
        same("get /vtop/open/page", Vtop.asked.first())
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "signin: what is private is in no file as it is" to {
        write("23BCE0001", "Registration number")
        write("hunter2hunter2", "Password")
        press("Sign in")
        shows("Enter the code from your email")
        ready()
        type("123456")
        press("Sign in")
        shows("Signed in as 23BCE0001")
        runner.runOnMainSync { activity.moveTaskToBack(true) }
        val folder = File(runner.targetContext.filesDir, "saved")
        fun files() = folder.listFiles().orEmpty().joinToString("") { it.readBytes().toString(Charsets.ISO_8859_1) }
        until("the files") { "login" in files() }
        check("hunter2" !in files()) { "the password can be read" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "keeps: a bad moment of the phone's secure store loses nothing" to {
        shows("nothing yet")
        press("Keep it")
        shows("kept")
        close()
        // The key can't be read, but it isn't gone.
        val key = File(runner.targetContext.noBackupFilesDir, "vault")
        val aside = File(key.path + ".aside")
        check(key.renameTo(aside) && key.mkdir()) { "the key can't be moved" }
        try {
            World(runner, "keeps").run {
                shows("nothing yet")
                close()
            }
        } finally {
            check(key.delete() && aside.renameTo(key)) { "the key can't come back" }
        }
        World(runner, "keeps").run {
            shows("kept")
            close()
        }
    },

    "stays: clear cache keeps saved device sources offline" to {
        shows("Seat 14A — Gate B3")
        shows("Lounge open until 22:00")
        close()
        val deviceFiles = File(runner.targetContext.noBackupFilesDir, "saved").list().orEmpty()
        val cacheFiles = File(runner.targetContext.cacheDir, "saved").list().orEmpty()
        check(deviceFiles.any { it.startsWith("device-") }) { "no device file: ${deviceFiles.toList()}" }
        check(cacheFiles.any { it.startsWith("cache-") }) { "no cache file: ${cacheFiles.toList()}" }
        // Simulate Android "Clear cache" and going offline.
        File(runner.targetContext.cacheDir, "saved").deleteRecursively()
        Vtop.online = false
        World(runner, "stays").run {
            shows("Seat 14A — Gate B3")
            shows("no news")
            close()
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "signin: an answer comes to the new activity" to {
        write("23BCE0001", "Registration number")
        write("secret", "Password")
        press("Sign in")
        recreate()
        shows("Enter the code from your email")
        ready()
        type("123456")
        press("Sign in")
        shows("Signed in as 23BCE0001")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "broken: an app that can't go on says so, and begins again" to {
        fun page() = activity.window.decorView.parts()
        fun part(words: String) = page().firstOrNull { it is TextView && it.text.toString() == words }
        until("the page") { part("Something went wrong") != null }
        shot("failed")
        check(spoken().any { it.className == "android.widget.Button" && it.text?.toString()?.lowercase() == "try again" }) { "no button" }
        check(DemoActivity.troubles.any { "the app has no screen after a bug Range" in it }) { "${DemoActivity.troubles}" }
        // The plugin was there before the first event, and heard of all in its order (lower-RAM devices also log a memory cap notice).
        val heard = Heard.all.toList().run { drop(lastIndexOf("ready")) }.filterNot { it.startsWith("said Memory lowered to ") }
        same(listOf("ready", "said start 1", "the wait took true"), heard.dropLast(1), "$heard")
        check(Regex("bug Range( \\d+:\\d+)+ in \"\"").matches(heard.last())) { heard.last() }
        // In an app of a developer it says more.
        same(null, main { page().firstOrNull { it is TextView && "Range" in it.text } })
        main { part("Try again")!!.performClick() }
        until("the app") { activity.renderer.view.isAttachedToWindow && activity.renderer.view.words() == listOf("Start 2") }
        key(KeyEvent.KEYCODE_BACK)
        until("the end") { finishing }
    },

    "jobs: one engine works with a screen and without one" to {
        val app = DemoActivity.engine(runner.targetContext, "jobs")
        val ends = java.util.concurrent.LinkedBlockingQueue<String>()
        fun job(name: String, most: Long = 20_000) = app.job("jobs.$name", most) { ends += "$name $it" }
        fun end() = ends.poll(20, java.util.concurrent.TimeUnit.SECONDS)
        shows("0 done")
        job("Count")
        same("Count null", end())
        shows("1 done")
        // The app is closed. The first of these waits until the engine of the screen has written everything.
        restart {
            for (name in listOf("Count", "Fails", "Never")) job(name)
            same(listOf("Count null", "Fails no network", "Never the app has no such job now"), List(3) { end() })
            job("Slow", 100)
            same("Slow it took too long", end())
            // The next one still runs when the user opens the app.
            job("Slow")
        }
        shows("slow: begins")
        press("Enough")
        shows("slow: over")
        shows("3 done")
        same("Slow null", end())
        // Leaving the app doesn't end what runs, and coming back finds it.
        restart()
        shows("3 done")
        job("Slow")
        shows("slow: begins")
        restart { same(null, ends.poll(300, java.util.concurrent.TimeUnit.MILLISECONDS), "the job without the app") }
        shows("slow: begins")
        press("Enough")
        shows("4 done")
        same("Slow null", end())
        // Nobody comes back after the last screen.
        job("Slow", 2000)
        shows("slow: begins")
        key(KeyEvent.KEYCODE_BACK)
        until("the end of the activity") { finishing }
        same("Slow it took too long", end())
        job("Count")
        same("Count null", end())
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "moves: what follows scrolling runs without the engine" to {
        val title = main { box("Fades") }
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { !it.sideways } }
        same(1f, title.alpha)
        // Android guesses a little ahead of a finger, and here only what the renderer does alone counts.
        val came = java.util.concurrent.CopyOnWriteArrayList<String>()
        DemoActivity.watch = { what, bytes -> came += "$what of ${bytes.remaining()} bytes" }
        main { list.scrollTo(0, (100 * unit()).roundToInt()) }
        same(true, title.alpha in 0.49f..0.51f, "half of the way, at ${title.alpha}")
        down(500, 1700)
        move(500, 1700, 500, 1000)
        up(500, 1000)
        until("the end of it") { title.alpha == 0f && title.translationY < -19 * unit() }
        same(emptyList<String>(), came.toList(), "events and blocks")
    },

    "moves: steps run by themselves, once" to {
        val badge = main { box("0") }
        until("the end of the steps") { badge.scaleX == 1f }
        val seen = java.util.Collections.synchronizedSet(sortedSetOf<Float>())
        main { badge.viewTreeObserver.addOnPreDrawListener { seen += badge.scaleX; true } }
        val blocks = AtomicInteger()
        DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        press("Again")
        until("more than its size") { seen.isNotEmpty() && seen.last() > 1.05f }
        until("the end of the steps") { box("1").scaleX == 1f }
        // The one with the new number, whatever moved.
        same(1, blocks.get(), "blocks")
        // This one never ends.
        // It swings through the middle, where nothing is turned.
        var turned: View? = null
        until("a bell that isn't upright") { turning().also { turned = it } != null }
        val bell = turned!!
        val before = main { bell.rotation }
        until("another angle") { bell.rotation != before }
    },

    "moves: tap a neighbour and swipe the list on its page" to {
        press("Days")
        shows("Day 0")
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        val (x, y) = main { IntArray(2).also(pager::getLocationInWindow) }
        val width = main { pager.width }
        val dp = main { unit() }
        val step = width - 2 * Math.round(36 * dp) + Math.round(12 * dp)
        tap(x + width - Math.round(12 * dp), y + Math.round(36 * dp))
        until("Tuesday in the middle") { pager.scrollX == step }
        shows("Day 1")
        val listY = y + main { pager.height } - Math.round(50 * dp)
        drag(x + width * 3 / 4, listY, x + width / 5, listY)
        until("Wednesday in the middle") { pager.scrollX == 2 * step }
        shows("Day 2")
        main { check(pager.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, null)) }
        until("one page back") { pager.scrollX == step }
        shows("Day 1")
        turn(true)
        until("Tuesday after a turn") { pager.width > width && pager.scrollX == pager.width - width + step }
        turn(false)
    },

    "moves: a pager stops at a page and tells which" to {
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        val at = main { IntArray(2).also(pager::getLocationInWindow)[1] + pager.height / 2 }
        val width = main { pager.width }
        drag(900, at, 300, at)
        until("the second page") { pager.scrollX == width }
        shows("page 1")
        shot("moves")
        // Not far enough, and slowly: it goes back.
        drag(500, at, 420, at)
        until("the same page") { pager.scrollX == width }
        press("Last")
        until("the last page") { pager.scrollX == 2 * width }
        shows("page 2")
        turn(true)
        until("the last page in the wide window") { pager.width > width && pager.scrollX == 2 * pager.width }
        turn(false)
        until("the first window") { pager.width == width && pager.scrollX == 2 * width }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "moves: a finger pulls the sheet away, and its list goes first" to {
        press("Sheet")
        shows("A sheet")
        Thread.sleep(400)
        fun sheet() = box("A sheet")
        val (title, list) = main {
            fun middle(view: View) = IntArray(2).also(view::getLocationInWindow).let { it[1] + view.height / 2 }
            val inside = renderer.view.parts().filterIsInstance<ScrollPart>().last { !it.sideways }
            middle(showing("A sheet")!!) to middle(inside)
        }
        fun inside() = renderer.view.parts().filterIsInstance<ScrollPart>().last { !it.sideways }
        // Up in the list only scrolls it.
        drag(500, list, 500, list - 200)
        until("the list") { inside().scrollY > 100 && sheet().translationY == 0f }
        // Down brings the list back first, and then the sheet comes along.
        down(500, list)
        move(500, list, 500, list + 500)
        until("both") { inside().scrollY == 0 && sheet().translationY > 100 }
        shot("moves-sheet")
        up(500, list + 500)
        settle()
        if (main { showing("A sheet") } == null) press("Sheet")
        until("its place") { showing("A sheet") != null && sheet().translationY == 0f }
        Thread.sleep(400)
        down(500, title)
        move(500, title, 500, title + 500, steps = 6, rest = false)
        up(500, title + 500)
        until("the end of the sheet") { renderer.view.words().none { it == "A sheet" } }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "moves: a card follows its finger, and rests where the script says" to {
        val card = main { box("Pull me") }
        val at = main { IntArray(2).also(card::getLocationInWindow).let { it[0] + card.width / 2 to it[1] + card.height / 2 } }
        val blocks = AtomicInteger()
        DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        same(false, main { card.isFocusable }, "a stop of the Tab key")
        val far = (80 * unit()).roundToInt()
        down(at.first, at.second)
        move(at.first, at.second, at.first + far, at.second)
        settle()
        same(true, main { card.translationX } in 40 * unit()..90 * unit(), "with the finger")
        same(true, main { card.alpha } < 0.9f, "it fades")
        // No script ran for any of these frames.
        same(0, blocks.get(), "blocks")
        up(at.first + far, at.second)
        until("its place") { kotlin.math.abs(card.translationX - 100 * unit()) < 1.5f }
        shows("rests at 100")
        // Nothing holds it there but the renderer, also when the screen is drawn again.
        press("Again")
        settle()
        same(true, main { box("Pull me").translationX } > 98 * unit(), "still there")
        shot("moves-drag")
    },

    "kit: the Tab key goes to each control, and Enter presses it" to {
        shows("The kit")
        val seen = ArrayList<String>()
        fun focused() = renderer.view.findFocus() as? BoxPart
        while (seen.size < 12 && seen.lastOrNull() != "How loud") {
            key(KeyEvent.KEYCODE_TAB)
            settle()
            val part = main { focused() }
            if (part == null) {
                check(main { renderer.view.findFocus() is EditText }) { "nothing has the focus after $seen" }
                seen += "a field"
                continue
            }
            seen += main { part.contentDescription ?: part.words().joinToString(" ") }.toString()
            if (seen.last() == "Loud alarms") {
                key(KeyEvent.KEYCODE_ENTER)
                val until = SystemClock.uptimeMillis() + 5000
                fun on() = said("kit-keys").any { it.startsWith("Switch \"Loud alarms\"") && it.endsWith(" on") }
                while (!on()) check(SystemClock.uptimeMillis() < until) { "Enter doesn't press the switch: ${said("kit-keys")}" }
                shot("kit-keys")
            }
        }
        // The one that is off is left out.
        same(listOf("Loud alarms", "✓ I agree to the terms of the library", "Only small ones", "Small", "Medium", "Large", "How loud"), seen, "the stops")
        repeat(3) { key(KeyEvent.KEYCODE_DPAD_RIGHT) }
        until("the slider") {
            val part = focused()
            if (android.os.Build.VERSION.SDK_INT >= 30) part?.stateDescription != "50%"
            else part?.createAccessibilityNodeInfo()?.contentDescription != "How loud, 50%"
        }
        press("People")
        press("Dialog")
        shows("Delete it?")
        repeat(5) {
            key(KeyEvent.KEYCODE_TAB)
            settle()
            check(main { focused()?.words() } in listOf(listOf("Keep"), listOf("Delete"))) { "${main { focused()?.words() }} is behind the dialog" }
        }
    },

    "moves: a mouse wheel scrolls, and turns a page" to {
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { !it.sideways } }
        val pager = main { renderer.view.parts().filterIsInstance<ScrollPart>().single { it.sideways } }
        fun middle(view: View) = main { IntArray(2).also(view::getLocationInWindow).let { it[0] + view.width / 2 to it[1] + view.height / 2 } }
        val (x, y) = middle(list)
        wheel(x, y, down = 2f)
        until("the lines") { list.scrollY > 50 }
        wheel(x, y, down = -5f)
        until("the first line") { list.scrollY == 0 }
        val (across, at) = middle(pager)
        wheel(across, at, sideways = 1f)
        until("the second page") { pager.scrollX == pager.width }
        shows("page 1")
        // A wheel that goes down isn't for a pager.
        wheel(across, at, down = 1f)
        same(pager.width, main { pager.scrollX })
        // In a wide window, further to the right than the window is high.
        turn(true)
        until("the wide window") { renderer.view.width > renderer.view.height }
        settle()
        val low = middle(list).second
        wheel(main { renderer.view.width } * 3 / 4, low, down = 2f)
        until("the lines in the wide window") { list.scrollY > 50 }
        turn(false)
    },

    "phrases: a finger, the keyboard and a screen reader follow a link in a text" to {
        val words = "I agree to the terms of use and to the rules."
        fun text() = showing(words) as TextPart
        /** The middle of these letters in the window. */
        fun at(part: String) = main {
            val place = IntArray(2).also(text()::getLocationInWindow)
            val layout = text().lines!!.layout
            val from = words.indexOf(part)
            val line = layout.getLineForOffset(from + 1)
            val across = (layout.getPrimaryHorizontal(from + 1) + layout.getPrimaryHorizontal(from + 2)) / 2
            place[0] + across.roundToInt() to place[1] + (layout.getLineTop(line) + layout.getLineBottom(line)) / 2
        }
        shows(words)
        shot("links")
        at("agree").let { (x, y) -> tap(x, y) }
        same(false, "terms" in texts(), "a tap on the words before it")
        at("rules").let { (x, y) -> tap(x, y) }
        until("the rules") { showing("rules") != null }
        at("terms").let { (x, y) -> tap(x, y) }
        until("the terms") { showing("terms") != null }
        // A finger that moves on wants something else.
        at("rules").let { (x, y) -> drag(x, y, x, y + 300) }
        same(true, "terms" in texts(), "still the last one")
        press("Help")
        until("the link alone") { showing("help") != null }
        // What was found has a colour behind it.
        val found = main { showing("Bread and seaweed")!!.run { IntArray(2).also(::getLocationInWindow).let { Rect(it[0], it[1], it[0] + width, it[1] + height) } } }
        val pixels = pixels()
        check((found.left until found.right).any { pixels.getPixel(it, found.top + 4) == 0xFFFFE066.toInt() }) { "no colour behind" }

        // TalkBack reads the spans of a node, and calls them through this.
        val node = spoken().single { it.text?.toString() == words }
        val spans = (node.text as android.text.Spanned).let { it.getSpans(0, it.length, android.text.style.ClickableSpan::class.java) }
        same(2, spans.size, "links for a screen reader")
        spans[1].onClick(renderer.view)
        until("the rules") { showing("rules") != null }

        // The first key after a finger goes to the first stop, which is the first link.
        key(KeyEvent.KEYCODE_TAB)
        until("the focus") { text().isFocused }
        key(KeyEvent.KEYCODE_ENTER)
        until("the terms") { showing("terms") != null }
        key(KeyEvent.KEYCODE_TAB)
        key(KeyEvent.KEYCODE_ENTER)
        until("the rules") { showing("rules") != null }
        key(KeyEvent.KEYCODE_TAB)
        until("the next text") { showing("Help")!!.isFocused }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "phrases: a text changes while a finger is on its link" to {
        fun at(words: String, part: String) = main {
            val text = showing(words) as TextPart
            val place = IntArray(2).also(text::getLocationInWindow)
            val from = words.indexOf(part)
            place[0] + text.lines!!.layout.getPrimaryHorizontal(from + 1).roundToInt() to place[1] + text.height / 2
        }
        fun held(words: String, part: String, then: String) {
            shows(words)
            press("Change")
            val (x, y) = at(words, part)
            down(x, y)
            shows(then)
            // It's drawn at least once with the finger on it.
            settle()
            up(x, y)
            settle()
        }
        held("Not yet, but in a while, read about it", "about", "Now go")
        check("went" !in texts()) { "it followed a link that nobody touched" }
        press("Back")
        // This one is only at another place, and means the same.
        held("9 seconds Stop", "Stop", "10 seconds Stop")
        shows("stopped")
    },

    "phrases: what a swipe does has a name for a long press and a screen reader" to {
        fun card(text: String): BoxPart {
            var step = showing(text)!!
            while (true) {
                val box = step as? BoxPart
                if (box != null && !box.offers.isNullOrEmpty()) return box
                step = step.parent as View
            }
        }
        val milk = spoken().single { node -> node.actionList.any { it.label == "Remove Milk" } }
        same(false, milk.isLongClickable, "a second way to the same")
        check(milk.performAction(milk.actionList.single { it.label == "Remove Milk" }.id)) { "Android refuses the action" }
        until("the end of the milk") { showing("Milk") == null }
        val (x, y) = main { card("Bread").run { IntArray(2).also(::getLocationInWindow).let { it[0] + width - 40 to it[1] + height / 2 } } }
        down(x, y)
        SystemClock.sleep(800)
        up(x, y)
        // Android's own menu is a window of its own.
        val end = SystemClock.uptimeMillis() + 5000
        fun entry() = runner.uiAutomation.rootInActiveWindow?.findAccessibilityNodeInfosByText("Remove Bread")?.firstOrNull { it.text != null }
        while (entry() == null) {
            check(SystemClock.uptimeMillis() < end) { "no menu" }
            SystemClock.sleep(50)
        }
        shot("links-menu")
        val place = Rect().also { entry()!!.getBoundsInScreen(it) }
        tap(place.centerX(), place.centerY())
        until("the end of the bread") { showing("Bread") == null }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "days: a header stays at the top until the next one pushes it away" to {
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        /** From the top of the list. */
        fun top(text: String): Int? {
            var row = showing(text) ?: return null
            while (row.parent !== list) row = row.parent as View
            return (row.top + row.translationY - list.scrollY).roundToInt()
        }
        fun height(text: String): Int {
            var row = showing(text)!!
            while (row.parent !== list) row = row.parent as View
            return row.height
        }
        shows("Day 0")
        // Every frame counts, and no header may lag behind the rows or jump.
        val wrong = java.util.Collections.synchronizedList(ArrayList<String>())
        main {
            list.viewTreeObserver.addOnPreDrawListener {
                val days = list.parts().filterIsInstance<TextPart>().map { it.lines?.words.orEmpty() }.filter { it.startsWith("Day ") }
                val tops = days.associateWith { top(it)!! }
                val at = tops.filterValues { it <= 0 }.maxByOrNull { it.value }
                val next = tops.filterValues { it > 0 }.minByOrNull { it.value }
                val want = if (at != null && next != null) minOf(0, next.value - height(at.key)) else 0
                if (at == null || abs(at.value - want) > 1) wrong += "at ${list.scrollY}: $tops"
                true
            }
        }
        main { list.scrollTo(0, 300) }
        settle()
        same(0, main { top("Day 0") })
        shot("days")
        // What is drawn there is the header, and not the row that passes below it.
        val (x, y) = main { IntArray(2).also(list::getLocationInWindow).let { it[0] + list.width - 20 to it[1] + 10 } }
        val line = pixels().getPixel(x, y)
        main { list.scrollTo(0, 420) }
        same(line, pixels().getPixel(x, y), "the colour of the header")
        repeat(4) {
            down(500, 1900)
            move(500, 1900, 500, 700, steps = 6, rest = false)
            up(500, 700)
            Thread.sleep(500)
        }
        repeat(3) {
            down(500, 900)
            move(500, 900, 500, 1900, steps = 6, rest = false)
            up(500, 1900)
            Thread.sleep(500)
        }
        settle()
        check(wrong.isEmpty()) { "${wrong.size} frames, such as ${wrong.take(3)}" }
        check(main { list.scrollY } > 1000) { "it hardly moved" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "days: a finger pulls the list down to load it again" to {
        shows("asked 0")
        val list = main { renderer.view.parts().filterIsInstance<ScrollPart>().single() }
        fun pulled() = box("Class 1").translationY
        val from = main { IntArray(2).also(list::getLocationInWindow)[1] + 300 }
        // A little is no pull.
        drag(500, from, 500, from + (20 * unit()).roundToInt())
        until("its place") { pulled() == 0f }
        Thread.sleep(300)
        same(true, "asked 0" in texts(), "a little isn't enough")
        down(500, from)
        move(500, from, 500, from + (100 * unit()).roundToInt())
        shot("days-pull")
        up(500, from + (100 * unit()).roundToInt())
        shows("asked 1")
        until("its place") { (pulled() / unit()).roundToInt() == 72 }
        until("the end of loading") { pulled() == 0f }
        // Up in the list only scrolls it.
        drag(500, from + 600, 500, from)
        until("the rows") { list.scrollY > 100 }
        same(0f, main { pulled() })
        // A screen reader takes the finger for itself, so it finds a button.
        val button = spoken().single { it.contentDescription == "Refresh" }
        same("android.widget.Button", button.className.toString())
        button.performAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK)
        shows("asked 2")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "map: two fingers make a map larger, and one moves it" to {
        fun map(): BoxPart {
            var step = showing("The middle")!!
            // What the box with the zoom holds.
            while ((step.parent as BoxPart).run { width == step.width && height == step.height }.not() || step !is BoxPart) step = step.parent as View
            return step
        }
        shows("The middle")
        val (x, y) = main { map().run { IntArray(2).also(::getLocationInWindow).let { it[0] + width / 2 to it[1] + height / 2 } } }
        fun place(text: String) = main { Rect().also { showing(text)!!.getGlobalVisibleRect(it) } }
        val before = place("The middle")
        // On a button, which must not hear of it.
        pinch(x, y, 200, 500)
        val scale = main { map().scaleX }
        same(true, scale in 2f..3f, "how much larger: $scale")
        val after = place("The middle")
        // What is between the fingers stays there, and all else goes away from it.
        fun off(from: Int, to: Int, middle: Int) = abs(middle + (from - middle) * scale - to)
        val (offX, offY) = off(before.centerX(), after.centerX(), x) to off(before.centerY(), after.centerY(), y)
        same(true, offX < 4 && offY < 4, "in its place, but for $offX and $offY")
        shot("map")
        // Down and to the right as far as it goes, and what is there can be tapped at its new place.
        repeat(3) { drag(300, y, 900, y + 700) }
        val button = place("North west")
        same(true, button.width() > 0, "the corner")
        tap(button.centerX(), button.centerY())
        shows("1 taps")
        // Two quick taps make it as it was.
        fun twice() {
            // On a busy machine two taps can be too far apart. Alone they do nothing here, so then it's done again.
            do {
                down(x, y)
                up(x, y)
                val first = SystemClock.uptimeMillis()
                Thread.sleep(60)
                down(x, y)
                val apart = SystemClock.uptimeMillis() - first
                up(x, y)
                Thread.sleep(400)
            } while (apart > 250)
        }
        twice()
        until("its own size") { map().scaleX == 1f && map().translationX == 0f && map().translationY == 0f }
        twice()
        until("larger again") { map().scaleX == 2.5f }
        recreate()
        until("as large in the new activity") { map().scaleX == 2.5f }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "map: a tap has its place, and texts stand on one line" to {
        val box = main { renderer.view.parts().single { it.contentDescription == "Stars" } }
        val at = main { IntArray(2).also(box::getLocationInWindow) }
        tap(at[0] + box.width * 7 / 10, at[1] + box.height / 2)
        shows("4 stars")
        tap(at[0] + box.width / 10, at[1] + box.height / 2)
        shows("1 stars")
        // Without a finger it's the middle.
        main { box.performClick() }
        shows("3 stars")
        fun line(text: String) = main { (showing(text) as TextPart).run { IntArray(2).also(::getLocationInWindow)[1] + lines!!.baseline } }
        same(line("249"), line("rupees"), "a small text")
        same(true, abs(line("249") - line("Buy")) <= 1, "a button")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "spoken: the language of the app changes, turns the page, and is there at the next start" to {
        fun World.x(text: String) = IntArray(2).also(showing(text)!!::getLocationInWindow)[0]
        shows("Good morning")
        shows("1,234,567")
        // The phone's own time, zone and region.
        val now = java.time.ZonedDateTime.now()
        val times = listOf(now, now.minusMinutes(1)).map { android.text.format.DateFormat.getTimeFormat(runner.targetContext).format(java.util.Date.from(it.toInstant())) }
        check(texts().any { it in times }) { "none of $times in ${texts()}" }
        shows(now.format(java.time.format.DateTimeFormatter.ofPattern("MMMM d, yyyy", java.util.Locale.ENGLISH)))
        same(true, main { x("First") < x("Second") }, "from the left")
        press("+")
        shows("One tap")
        press("العربية")
        shows("صباح الخير")
        // Every state stays.
        shows("ضغطة واحدة")
        until("the other direction") { x("الأول") > x("الثاني") }
        shot("spoken")
        // Android's settings know it from Android 13 on; before that the app keeps the pick itself.
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            val manager = runner.targetContext.getSystemService(android.app.LocaleManager::class.java)
            same("ar", manager.applicationLocales.toLanguageTags())
            if (android.os.Build.VERSION.SDK_INT >= 34) same("en,ar,hi", android.app.LocaleConfig(runner.targetContext).supportedLocales?.toLanguageTags())
        } else {
            same("ar", runner.targetContext.getSharedPreferences("drip", 0).getString("language", null))
        }
        close()

        // Not one frame in another language.
        val first = java.util.concurrent.LinkedBlockingQueue<String>()
        DemoActivity.watch = { what, bytes -> if (what == "block") first += bytes.duplicate().let { ByteArray(it.remaining()).also(it::get) }.decodeToString() }
        World(runner, "spoken").run {
            shows("صباح الخير")
            same(true, "صباح" in first.first() && "Good" !in first.first(), "the first frame is in Arabic")
            if (android.os.Build.VERSION.SDK_INT >= 33) {
                // The user picks another one in the settings, and comes back.
                main { activity.moveTaskToBack(true) }
                until("the end of it") { !activity.window.decorView.isShown || activity.window.decorView.windowVisibility != View.VISIBLE }
                runner.targetContext.getSystemService(android.app.LocaleManager::class.java).applicationLocales = android.os.LocaleList.forLanguageTags("hi")
                runner.uiAutomation.executeShellCommand("am start -n drip.demo/.DemoActivity").close()
            } else {
                press("हिन्दी")
            }
            shows("सुप्रभात")
            until("the first direction") { showing("पहला") != null && x("पहला") < x("दूसरा") }
            shows("12,34,567")
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
            close()
        }
    },

    "attendance: courses come, a card opens, and back returns" to {
        shows("Can skip 2")
        shows("Attend 10")
        shows("No classes yet")
        shot("attendance")
        press("Operating Systems")
        until("the detail") { renderer.view.words() == listOf("Operating Systems") }
        shot("attendance-detail")
        key(KeyEvent.KEYCODE_BACK)
        shows("Can skip 2")
        same(false, finishing)
        turn(true)
        until("the wide window") { renderer.view.width > renderer.view.height && renderer.view.parts().any { it is BoxPart && it.width > renderer.view.height } }
        shot("attendance-wide")
        turn(false)
    },

    "attendance: the page follows the back gesture, and the one below can be seen" to {
        if (android.os.Build.VERSION.SDK_INT >= 34) {
            shows("Can skip 2")
            press("Operating Systems")
            until("the detail") { renderer.view.words() == listOf("Operating Systems") }
            fun page() = (renderer.view as android.view.ViewGroup).run { getChildAt(childCount - 1) }
            // What Android calls while a finger comes in from the edge.
            val gesture = drip.renderer.Gesture(renderer.screen.back)
            fun at(part: Float) = android.window.BackEvent(40f, 900f, part, android.window.BackEvent.EDGE_LEFT)
            main { gesture.onBackStarted(at(0f)) }
            shows("Can skip 2")
            val blocks = AtomicInteger()
            DemoActivity.watch = { _, _ -> blocks.incrementAndGet() }
            main { gesture.onBackProgressed(at(0.5f)) }
            same(true, main { page().scaleX } in 0.94f..0.96f, "half of the way")
            same(true, main { page().translationX } > 0f, "aside")
            same(0, blocks.get(), "events and blocks")
            shot("attendance-back")
            DemoActivity.watch = null
            main { gesture.onBackCancelled() }
            until("the page alone") { renderer.view.words() == listOf("Operating Systems") && page().scaleX == 1f }
            main {
                gesture.onBackStarted(at(0f))
                gesture.onBackProgressed(at(0.8f))
            }
            shows("Can skip 2")
            main { gesture.onBackInvoked() }
            until("the end of the detail") { renderer.view.words().let { "Can skip 2" in it } && (renderer.view as android.view.ViewGroup).childCount == 1 }
            same(false, finishing)
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        }
    },

    "views: a native view gets its text, tells of a tap, and goes away" to {
        // On the main thread, as `until` calls it.
        fun note() = renderer.view.parts().filterIsInstance<TextView>().firstOrNull { it.text.startsWith("note ") }
        until("the note") { note()?.text == "note 1" }
        // It can still move, when the bars of the phone come in.
        settle()
        val place = IntArray(2)
        val note = main { note()!! }
        main { note.getLocationInWindow(place) }
        same((100 * activity.resources.displayMetrics.density).roundToInt(), note.height, "the height that Drip gave it")
        tap(place[0] + 40, place[1] + 40)
        shows("pressed: note 1")
        press("Another")
        until("another text in the same view") { note.text == "note 2" }
        tap(place[0] + 40, place[1] + 40)
        shows("pressed: note 2")
        press("Away")
        until("no note") { note() == null }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "holds: a field, 1,000 rows and a button inside a view from a plugin" to {
        fun list() = renderer.view.parts().filterIsInstance<ScrollPart>().firstOrNull()
        fun field() = renderer.view.parts().filterIsInstance<EditText>().firstOrNull()
        fun pulled(text: String) = shows("$text pulls")
        /** A button without a finger, because one is down already. */
        fun click(text: String) = main { (showing(text)!!.parent as View).performClick() }

        press("Count")
        shows("1 times")
        val names = said("holds")
        for (line in listOf("Button \"Count\" clickable", "EditText \"Your name\" clickable hint=Your name", "TextView \"Row 1\"")) {
            check(names.any { it.startsWith(line) }) { "no $line in\n${names.joinToString("\n")}" }
        }

        // What is inside goes first. The plugin gets what that leaves.
        val (x, y) = main { IntArray(2).also(list()!!::getLocationInWindow).let { it[0] + list()!!.width / 2 to it[1] + 200 } }
        drag(x, y + 500, x, y)
        until("the list") { list()!!.scrollY > 300 }
        drag(x, y, x, y + 200)
        shows("0 pulls")
        main { list()!!.goTo(0, 0, 0) }
        settle()
        drag(x, y, x, y + 400)
        pulled("1")
        until("its place") { (list()!!.parent as View).translationY == 0f }
        // On a button, nothing else wants to go down.
        val (atX, atY) = main { showing("Count")!!.let { view -> IntArray(2).also(view::getLocationInWindow).let { it[0] + 10 to it[1] + 10 } } }
        drag(atX, atY, atX, atY + 300)
        pulled("2")
        shows("1 times")

        // Moved while someone types.
        write("Ada", "Your name")
        shows("times, Ada")
        until("the keyboard") { keyboardOpen() }
        click("Low")
        until("its new place") { (list()!!.parent as View).translationY == 150f }
        type(" L")
        shows("times, Ada L")
        press("Count")
        shows("2 times")
        key(KeyEvent.KEYCODE_TAB)

        // Taken out under a finger and the keyboard, and put back.
        press("Ada L")
        until("the field") { field()!!.isFocused }
        val then = main { list()!!.goTo(0, 700, 0); list()!! }
        settle()
        val low = main { IntArray(2).also(then::getLocationInWindow)[1] + 60 }
        down(x, low)
        move(x, low, x, low - 30, rest = false)
        click("Out")
        until("nothing inside") { list() == null }
        move(x, low - 30, x, low - 100, rest = false)
        up(x, low - 100)
        until("the end of the keyboard") { !keyboardOpen() }
        val left = main { then.scrollY }
        click("Out")
        until("the list again") { list() === then }
        settle()
        same(left, main { list()!!.scrollY }, "where it was")
        pulled("2")
        press("Ada L")
        type("!")
        shows("times, Ada L!")
        key(KeyEvent.KEYCODE_BACK)
        until("no keyboard") { !keyboardOpen() }

        // Low and not clipped, it covers what is below it.
        fun below(): Boolean {
            val at = main { (list()!!.parent.parent as View).let { IntArray(2).also(it::getLocationInWindow)[1] + it.height } }
            val image = pixels()
            return image.getPixel(x, at + 50) == image.getPixel(x, at - 50)
        }
        shot("holds")
        same(true, below(), "rows below")
        click("Clip")
        settle()
        same(false, below(), "rows below, with its edges cut")

        // Another activity makes another object of the plugin, and what was inside goes on.
        val before = main { list()!!.scrollY }
        recreate()
        shows("times, Ada L!")
        until("the list") { list().let { it != null && it !== then && it.scrollY == before } }
        press("Count")
        shows("3 times")
        press("Away")
        until("nothing left") { list() == null && field() == null }
        press("Away")
        shows("Row 1")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "rows: what a plugin holds moves with its row, and is there again after a job without the app" to {
        fun field() = renderer.view.parts().filterIsInstance<EditText>().firstOrNull()
        /** The one view that the plugin got, for the row with this text. */
        fun held(text: String): View? = generateSequence(showing(text)) { it.parent as? View }.firstOrNull { it is Content }
        /** While the keyboard comes or goes, a row can be away for a moment. */
        fun <T> with(text: String, run: (View) -> T): T {
            var done: List<T> = emptyList()
            until("\"$text\" on the screen") {
                done = listOfNotNull(showing(text)).map(run)
                done.isNotEmpty()
            }
            return done.single()
        }
        fun place(text: String) = IntArray(2).also(showing(text)!!::getLocationInWindow)[1]
        fun top(text: String) = with(text) { place(text) }
        fun click(text: String) = with(text) { (it.parent as View).performClick() }
        fun pull(text: String) {
            val (x, y) = with(text) { row -> IntArray(2).also(row::getLocationInWindow).let { it[0] + 10 to it[1] + 10 } }
            drag(x, y, x, y + 200)
        }

        press("One has 0")
        shows("One has 1")
        write("Ad", "Words")
        shows("pulls, Ad")
        val before = with("One has 1") { held("One has 1")!! }
        val typed = main { field()!! }
        check(top("One has 1") < top("Two has 0")) { "the first row isn't the first" }
        // With the keyboard open. Neither the view of the plugin nor what is inside is made again.
        click("Turn")
        until("the new order") { showing("One has 1") != null && showing("Two has 0") != null && place("One has 1") > place("Two has 0") }
        settle()
        check(main { held("One has 1") === before && field() === typed && typed.isFocused }) { "it was made again" }
        type("a")
        shows("pulls, Ada")
        key(KeyEvent.KEYCODE_BACK)
        press("One has 1")
        shows("One has 2")
        // The functions of the plugin still belong to the same item.
        pull("Two has 0")
        shows("2 pulls")
        pull("One has 2")
        shows("3 pulls")

        // The user leaves while a job runs, and comes back to the same screen.
        val app = DemoActivity.engine(runner.targetContext, "rows")
        val ends = java.util.concurrent.LinkedBlockingQueue<String>()
        app.job("rows.Slow", 60_000) { ends += "$it" }
        shows("slow: begins")
        restart { same(null, ends.poll(300, java.util.concurrent.TimeUnit.MILLISECONDS), "the job without the app") }
        shows("slow: begins, 3 pulls, Ada")
        shows("One has 2")
        same(false, main { held("One has 2") === before }, "the view of the activity before")
        same("Ada", main { field()!!.text.toString() })
        check(top("One has 2") > top("Two has 0")) { "the order is another one" }
        press("Two has 0")
        shows("Two has 1")
        pull("Three has 0")
        shows("6 pulls")
        press("Enough")
        shows("slow: over")
        same("null", ends.poll(20, java.util.concurrent.TimeUnit.SECONDS))
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "works: taps go on while a worker does its part, and its bug ends one event" to {
        press("Rows")
        shows("got 5001 first 14997")
        fun workers() = File("/proc/self/task").listFiles().orEmpty().filter { runCatching { File(it, "comm").readText().trim() }.getOrNull() == "drip-worker" }
        press("Spin")
        shows("turns true")
        press("Tap")
        shows("taps 1")
        press("Tap")
        shows("taps 2")
        // Drawing goes first. The nice value is the 17th after the name, which ends with the last bracket.
        val nice = workers().map { File(it, "stat").readText().substringAfterLast(") ").split(" ")[16] }
        check(nice.isNotEmpty() && nice.all { it == "10" }) { "nice $nice" }
        press("Enough")
        shows("got over")
        press("Late")
        shows("got late")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        press("Boom")
        until("the bug") { DemoActivity.troubles.any { "bug Range" in it } }
        shows("got late")
        press("Tap")
        shows("taps 3")
        same(1, DemoActivity.troubles.size, "${DemoActivity.troubles}")
    },

    "native: every type and every end of a call, with a plugin in Kotlin" to {
        until("the end") { renderer.view.words().any { it == "over" } }
        check("all good" in texts()) { "${texts()}" }
        // The script only hears that something went wrong. The developer hears what threw, without its message.
        same(listOf("the plugin for `all.All.breaks` threw java.lang.IllegalStateException"), DemoActivity.troubles.toList(), "troubles")
    },

    "phone: a screen reader reaches every part in order with a name" to {
        File(activity.cacheDir, "pictures").deleteRecursively()
        shows("7 / 10")
        until("the picture") { renderer.view.parts().any { it is drip.renderer.ImagePart && it.width > 0 && it.isPictured } }
        val lines = said("phone-access")
        named(lines)
        val expected = listOf(
            "ImageView \"Your photo\"",
            "Button \"Get the sheet\" clickable",
            "Button \"Check for updates\" clickable",
            "TextView \"Compilers\"",
            "TextView \"9 / 10\"",
            "Button \"Share\" clickable",
            "TextView \"Physics\"",
            "TextView \"7 / 10\"",
            "Button \"Share\" clickable",
        )
        var cursor = 0
        for (want in expected) {
            val found = lines.subList(cursor, lines.size).indexOf(want)
            check(found >= 0) { "missing \"$want\" after index $cursor in:\n${lines.joinToString("\n")}" }
            cursor += found + 1
        }
        val shared = java.util.concurrent.LinkedBlockingQueue<android.content.Intent>()
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: android.content.Intent): android.app.Instrumentation.ActivityResult? {
                if (intent.action != android.content.Intent.ACTION_CHOOSER) return null
                shared += intent
                return android.app.Instrumentation.ActivityResult(android.app.Activity.RESULT_OK, null)
            }
        }
        runner.addMonitor(monitor)
        try {
            val firstShare = spoken().first { it.isVisibleToUser && it.className == "android.widget.Button" && it.contentDescription == "Share" }
            check(firstShare.performAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK)) { "Share action refused" }
            val chooser = shared.poll(5, java.util.concurrent.TimeUnit.SECONDS) ?: throw Wrong("nothing was shared")
            @Suppress("DEPRECATION")
            val sent = chooser.getParcelableExtra<android.content.Intent>(android.content.Intent.EXTRA_INTENT)!!
            same("Compilers: 9 / 10", sent.getStringExtra(android.content.Intent.EXTRA_TEXT))
        } finally {
            runner.removeMonitor(monitor)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "demo: a screen reader taps a row, hears the change, and scrolls" to {
        shows("10,000 rows")
        check(spoken().none { it.className == "android.view.ViewGroup" && it.isFocusable && it.text.isNullOrEmpty() && it.contentDescription.isNullOrEmpty() }) {
            "unlabeled focusable ViewGroup steals screen reader focus"
        }
        val lines = said("demo-access")
        named(lines)
        val want = listOf(
            "TextView \"10,000 rows\"",
            "EditText \"Your name\" clickable hint=Your name",
            "TextView \"Tap a row, or type your name\"",
            "ScrollView \"\" scrollable",
            "Button \"Row 1, not yet\" clickable",
            "Button \"Row 2, not yet\" clickable",
        )
        var cursor = 0
        for (item in want) {
            val at = lines.subList(cursor, lines.size).indexOf(item)
            check(at >= 0) { "missing \"$item\" after $cursor in:\n${lines.take(15).joinToString("\n")}" }
            cursor += at + 1
        }
        val heard = java.util.concurrent.CopyOnWriteArrayList<String>()
        runner.uiAutomation.setOnAccessibilityEventListener { event ->
            val src = event.source
            when (event.eventType) {
                android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED ->
                    if (src != null) heard += "changed ${src.className} ${src.contentDescription ?: src.text}"
                android.view.accessibility.AccessibilityEvent.TYPE_VIEW_SCROLLED ->
                    heard += "scrolled ${event.scrollY}/${event.maxScrollY}"
            }
        }
        try {
            val row1 = spoken().first { it.contentDescription == "Row 1, not yet" }
            check(row1.performAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK)) { "Row 1 click refused" }
            until("spoken row change") {
                heard.any { it == "changed android.widget.Button Row 1, 1 tap" }
            }
            val list = spoken().first { it.className == "android.widget.ScrollView" && it.isScrollable }
            check(list.performAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)) { "scroll refused" }
            until("spoken scroll event") {
                heard.any { it.startsWith("scrolled ") && it.removePrefix("scrolled ").substringBefore("/").toInt() > 0 && it.substringAfter("/").toInt() > 0 }
            }
            until("new rows reachable") {
                spoken().any { it.isVisibleToUser && it.contentDescription?.toString()?.startsWith("Row 1") == false && it.contentDescription?.toString()?.startsWith("Row ") == true }
            }
        } finally {
            runner.uiAutomation.setOnAccessibilityEventListener(null)
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "kit, bold, large, dense: bold text, largest display size, and font scale 2.0 stay readable" to {
        shows("The kit")
        shot("kit-bold-large-dense")
        val lines = said("kit-bold-large-dense")
        named(lines)
        whole()
        if (android.os.Build.VERSION.SDK_INT >= 31) {
            val weights = main { renderer.view.parts().filterIsInstance<TextPart>().mapNotNull { it.lines?.layout?.paint?.typeface?.weight } }
            check(weights.isNotEmpty() && weights.all { it >= 700 }) { "expected bold weights >= 700, got $weights" }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "moves: remove animations stops tracks and jumps transitions" to {
        fun scale(value: String) = runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $value").close()
        val old = runner.uiAutomation.executeShellCommand("settings get global animator_duration_scale").let { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().use { it.readText().trim() }
        }.takeIf { it.isNotEmpty() && it != "null" } ?: "1"
        try {
            scale("0")
            until("animators disabled") { !android.animation.ValueAnimator.areAnimatorsEnabled() }
            press("Again")
            shows("1")
            // Steps jump straight to their end instead of scaling up and down.
            same(1f, main { box("1").scaleX }, "badge scale with remove animations")
            // Repeating tracks stop moving and rest at their first point.
            val bell = main { renderer.view.parts().first { it.contentDescription == "Bell" }.parent as BoxPart }
            until("bell stops") { bell.rotation == 0f }
            Thread.sleep(300)
            same(0f, main { bell.rotation }, "repeating track stayed still")
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            scale(old)
            until("animators restored") { old == "0" || android.animation.ValueAnimator.areAnimatorsEnabled() }
        }
    },

    "moves: spring exit removes the view, and remove animations jumps springs" to {
        fun card() = showing("Spring card")!!.parent as BoxPart
        fun tapWord(text: String) {
            until("\"$text\"") { showing(text)?.isShown == true }
            val (x, y) = main {
                val view = showing(text)!!
                IntArray(2).also(view::getLocationOnScreen).let { it[0] + view.width / 2 to it[1] + view.height / 2 }
            }
            down(x, y)
            SystemClock.sleep(30)
            up(x, y)
        }
        tapWord("Card")
        shows("Spring card")
        until("card entered") { card().alpha == 1f }
        tapWord("Card")
        // Engine drops the exiting card after the spring settles (~578ms for k=300, damping=0.7).
        until("card removed after spring exit") {
            renderer.view.parts().none { it is TextPart && it.lines?.words == "Spring card" }
        }
        // With remove animations, a spring jumps straight to its end.
        fun scale(value: String) = runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $value").close()
        val old = runner.uiAutomation.executeShellCommand("settings get global animator_duration_scale").let { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().use { it.readText().trim() }
        }.takeIf { it.isNotEmpty() && it != "null" } ?: "1"
        try {
            scale("0")
            until("animators disabled") { !android.animation.ValueAnimator.areAnimatorsEnabled() }
            tapWord("Card")
            shows("Spring card")
            same(1f, main { card().alpha }, "card entered immediately with remove animations")
            tapWord("Card")
            until("card removed immediately") {
                renderer.view.parts().none { it is TextPart && it.lines?.words == "Spring card" }
            }
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            scale(old)
            until("animators restored") { old == "0" || android.animation.ValueAnimator.areAnimatorsEnabled() }
        }
    },

    "moves: 30 flying parts run without scripts or layout, with time and spring" to {
        fun centerOf(text: String): Pair<Int, Int> {
            until("\"$text\"") { showing(text)?.isShown == true }
            return main {
                val view = showing(text)!!
                IntArray(2).also(view::getLocationOnScreen).let { it[0] + view.width / 2 to it[1] + view.height / 2 }
            }
        }
        val (bx, by) = centerOf("Blocks")
        down(bx, by)
        SystemClock.sleep(30)
        up(bx, by)
        shows("Fly spring")
        SystemClock.sleep(200)
        fun measure(button: String): Triple<Int, Int, Int> {
            val (x, y) = centerOf(button)
            val blocks = AtomicInteger()
            DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
            val gaps = java.util.Collections.synchronizedList(ArrayList<Long>())
            var active = true
            var last = 0L
            val cb = object : android.view.Choreographer.FrameCallback {
                override fun doFrame(now: Long) {
                    if (last != 0L) gaps += (now - last) / 1_000_000L
                    last = now
                    if (active) android.view.Choreographer.getInstance().postFrameCallback(this)
                }
            }
            main { android.view.Choreographer.getInstance().postFrameCallback(cb) }
            val rounds = 3
            repeat(rounds) {
                down(x, y)
                SystemClock.sleep(30)
                up(x, y)
                SystemClock.sleep(600)
            }
            main { active = false }
            DemoActivity.watch = null
            val all = gaps.toList()
            val late = all.count { it > 20L }
            val worst = all.maxOrNull()?.toInt() ?: 0
            // Exactly 1 engine block per tap: zero script runs and zero engine layouts during the frames of motion.
            check(blocks.get() == rounds) { "$button: expected $rounds engine blocks, got ${blocks.get()}" }
            android.util.Log.i("drip", "fly30 $button: ${all.size} frames, $late late (>20ms), worst ${worst}ms, ${blocks.get()} blocks")
            return Triple(all.size, late, worst)
        }
        val timed = measure("Fly time")
        val spring = measure("Fly spring")
        check(timed.first > 30 && spring.first > 30) { "too few frames: timed=$timed spring=$spring" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "slow: only the long loop in a tap warns, once, with file and line" to {
        shows("ready")
        press("Fast")
        until("fast done") { renderer.view.words().any { it.startsWith("fast ") } }
        same(emptyList<String>(), DemoActivity.slows.toList(), "fast tap must not warn")
        press("Worker")
        until("worker done") { renderer.view.words().any { it.startsWith("worker ") } }
        same(emptyList<String>(), DemoActivity.slows.toList(), "worker fn must not warn")
        press("Slow")
        until("slow done") { renderer.view.words().any { it.startsWith("slow ") } }
        until("slow warning") { DemoActivity.slows.isNotEmpty() }
        same(1, DemoActivity.slows.size, "one warning: ${DemoActivity.slows}")
        val msg = DemoActivity.slows[0]
        check(msg.startsWith("the tap on \"Slow\" held up the screen for ")) { msg }
        check("at slow.drip:" in msg && msg.endsWith("use a worker fn")) { msg }
        // A second tap on the same slow button does not warn again.
        press("Slow")
        Thread.sleep(200)
        same(1, DemoActivity.slows.size, "still one warning: ${DemoActivity.slows}")
    },

    "past: on scroll.past fires once each way and handles threshold, shrink and return" to {
        shows("open")
        shows("crossed 0")
        fun scroller() = renderer.view.parts().filterIsInstance<ScrollPart>().single()
        val sent = java.util.concurrent.CopyOnWriteArrayList<Int>()
        DemoActivity.watch = { what, bytes ->
            if (what == "event") sent += bytes.duplicate().get(0).toInt()
        }
        // Scroll well past 120 units, then further down: one `passed` event, zero per-frame `scrolled`.
        main { scroller().scrollTo(0, (200 * unit()).roundToInt()) }
        shows("folded")
        shows("crossed 1")
        main { scroller().scrollTo(0, (350 * unit()).roundToInt()) }
        settle()
        shows("crossed 1")
        same(1, sent.count { it == 18 }, "only one passed event going down")
        same(0, sent.count { it == 4 }, "no scrolled events on scroll")
        // Scroll back above 120 units.
        main { scroller().scrollTo(0, (40 * unit()).roundToInt()) }
        shows("open")
        shows("crossed 2")
        same(2, sent.count { it == 18 }, "only one passed event going up")
        // Go past again, then raise threshold above scroll, then lower it below scroll, then shrink content.
        main { scroller().scrollTo(0, (250 * unit()).roundToInt()) }
        shows("folded")
        shows("crossed 3")
        press("Raise")
        shows("open")
        shows("crossed 4")
        press("Lower")
        shows("folded")
        shows("crossed 5")
        press("Shrink")
        shows("open")
        shows("crossed 6")
        // The button is outside the scroll. Its tap must report the last move.
        press("Shrink")
        shows("Line 1")
        main { scroller().scrollTo(0, (250 * unit()).roundToInt()) }
        shows("folded")
        shows("crossed 7")
        main { scroller().scrollTo(0, 777) }
        press("Other")
        shows("Other screen")
        press("Back")
        shows("folded")
        settle()
        same(777, main { scroller().scrollY }, "plain scroll on return")
        shows("crossed 7")
        main { scroller().scrollTo(0, 0) }
        shows("open")
        shows("crossed 8")
        press("Other")
        shows("Other screen")
        press("Back")
        shows("open")
        same(0, main { scroller().scrollY }, "returned to the top")
        // Returning to a `list` restores its scroll position past 120, so `folded` stays true with no extra fire.
        press("List")
        shows("Line 1")
        main { scroller().scrollTo(0, (250 * unit()).roundToInt()) }
        shows("folded")
        shows("crossed 9")
        settle()
        press("Other")
        shows("Other screen")
        press("Back")
        shows("folded")
        settle()
        shows("crossed 9")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "scroll_to: opens at target, glides to unbuilt rows, finger wins, nested, sideways and keyboard" to {
        fun scrollers() = renderer.view.parts().filterIsInstance<ScrollPart>()
        fun visible(text: String): Boolean {
            val view = showing(text) ?: return false
            val rect = Rect()
            return view.isShown && view.getGlobalVisibleRect(rect) && rect.height() > 0 && rect.width() > 0
        }
        // First drawing opens straight at Class 45 without animation.
        shows("Class 45")
        val list = main { scrollers().single() }
        val atOpen = main { list.scrollY }
        check(atOpen > 2000) { "opened at $atOpen, expected far down at Class 45" }

        // Tap Top -> glides to Class 0.
        press("Top")
        until("reached Class 0") { list.scrollY == 0 && visible("Class 0") }

        // Tap Last -> glides smoothly across unbuilt varying-height rows and lands on Class 79.
        press("Last")
        until("reached Class 79") { visible("Class 79") }
        Thread.sleep(350)
        settle()
        shows("Class 79")

        // Tap Top, then immediately grab with finger mid-glide -> finger wins and stays where finger leaves it, even across rotation.
        val (tx, ty, cx, cy, beforeTop) = main {
            val topBtn = showing("Top")!!
            val tLoc = IntArray(2).also(topBtn::getLocationOnScreen)
            val lLoc = IntArray(2).also(list::getLocationOnScreen)
            listOf(tLoc[0] + topBtn.width / 2, tLoc[1] + topBtn.height / 2, lLoc[0] + list.width / 2, lLoc[1] + list.height / 2, list.scrollY)
        }
        down(tx, ty)
        SystemClock.sleep(20)
        up(tx, ty)
        until("glide started") { list.scrollY < beforeTop }
        down(cx, cy)
        Thread.sleep(100)
        val held = main { list.scrollY }
        check(held > 500) { "finger should have stopped glide before top, got $held" }
        up(cx, cy)
        Thread.sleep(400)
        settle()
        val after = main { list.scrollY }
        check(abs(after - held) < 200) { "finger won: stayed near $held, got $after" }
        recreate()
        turn(true)
        Thread.sleep(450)
        settle()
        val rotated = main { scrollers().single().scrollY }
        check(rotated > 500) { "after recreate and rotation list must stay where finger left it, not glide to top: $rotated" }
        turn(false)
        Thread.sleep(300)
        settle()
        val back = main { scrollers().single().scrollY }
        check(back > 500) { "after rotating back list must stay where finger left it: $back" }

        // Tap Now -> centers Class 45 in the list viewport.
        press("Now")
        until("Class 45 centered") {
            val sc = scrollers().single()
            val part = showing("Class 45") ?: return@until false
            val loc = IntArray(2).also(part::getLocationOnScreen)
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val mid = loc[1] + part.height / 2
            val sMid = sLoc[1] + sc.height / 2
            abs(mid - sMid) < (80 * unit()).roundToInt()
        }

        // Switch to nested + sideways + keyboard view.
        press("Nested")
        shows("Row 0")
        press("Chip14")
        until("nested chip-14 scrolled both scrolls") {
            val all = scrollers()
            all.size == 2 && all[0].scrollY > 500 && all[1].scrollX > 300
        }
        shows("Chip 14")

        // Open keyboard on Note input, then jump to End35: Row 35 must be visible above the keyboard.
        press("Note")
        until("keyboard open") { keyboardOpen() }
        press("End35")
        until("Row 35 visible above keyboard") { visible("Row 35") }
        check(spoken().any { it.isVisibleToUser && it.text?.toString() == "Row 35" }) {
            "screen reader must see Row 35 after scroll"
        }

        // With "Remove animations", scrolling jumps immediately.
        fun scale(value: String) = runner.uiAutomation.executeShellCommand("settings put global animator_duration_scale $value").close()
        val oldScale = runner.uiAutomation.executeShellCommand("settings get global animator_duration_scale").let { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().readText().trim().takeIf { it.isNotEmpty() && it != "null" } ?: "1"
        }
        scale("0")
        try {
            until("animators disabled") { !android.animation.ValueAnimator.areAnimatorsEnabled() }
            press("Nested")
            shows("Class 0")
            val list2 = main { scrollers().single() }
            press("Last")
            until("jumped to last without animation") { visible("Class 79") && list2.scrollY > 3000 }
            press("Top")
            until("jumped to top without animation") { list2.scrollY == 0 && visible("Class 0") }
        } finally {
            scale(oldScale)
            until("animators restored") { oldScale == "0" || android.animation.ValueAnimator.areAnimatorsEnabled() }
        }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "scroll_week: first frame shows Thursday at the left with no glide" to {
        val blocks = AtomicInteger()
        restart {
            DemoActivity.watch = { what, _ -> if (what == "block") blocks.incrementAndGet() }
        }
        val (scLeft, thuLeft, monRight, startX) = main {
            val sc = renderer.view.parts().filterIsInstance<ScrollPart>().single()
            val thu = showing("Thursday")!!
            val mon = showing("Monday")!!
            val sLoc = IntArray(2).also(sc::getLocationOnScreen)
            val tLoc = IntArray(2).also(thu::getLocationOnScreen)
            val mLoc = IntArray(2).also(mon::getLocationOnScreen)
            listOf(sLoc[0], tLoc[0], mLoc[0] + mon.width, sc.scrollX)
        }
        check(blocks.get() == 1) { "expected first block alone to bring Thursday to left, got ${blocks.get()} blocks" }
        check(startX > 0) { "expected sideways scroll offset > 0 on first frame, got $startX" }
        check(abs(thuLeft - scLeft) <= 2) { "Thursday left ($thuLeft) must align with scroll left ($scLeft) on first frame" }
        check(monRight <= scLeft) { "Monday ($monRight) must be scrolled off to the left of $scLeft" }
        Thread.sleep(300)
        val afterX = main { renderer.view.parts().filterIsInstance<ScrollPart>().single().scrollX }
        same(startX, afterX, "first-frame open must jump (way 0), not glide")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "display_size, narrow, large: scales to 412, preserves letter size, scales plugin view, rotates and switches live with zero flash" to {
        shows("Probe")
        val rawDensity = main { activity.resources.displayMetrics.density } // 480 dpi = 3.0
        val rawFont = main { activity.resources.configuration.fontScale } // 2.0
        val shortPx = main { minOf(renderer.view.width, renderer.view.height) }
        val expectedFactor = (shortPx / rawDensity / 412f).coerceIn(0.85f, 1.15f)
        val expectedUnit = rawDensity * expectedFactor

        fun probeBoxWidth() = main { (showing("Probe")!!.parent as View).width }
        fun probeTextPx() = main { (showing("Probe") as TextPart).lines!!.paragraph.style.size }
        fun pluginText() = renderer.view.parts().filterIsInstance<TextView>().single { it.text.toString() == "Plugin note" }

        // Frame 1 opened directly at the scaled width (zero flash at rawDensity).
        val w1 = probeBoxWidth()
        val wantW = (100f * expectedUnit).roundToInt()
        check(abs(w1 - wantW) <= 2) { "box width $w1, expected $wantW (raw ${(100f * rawDensity).roundToInt()})" }

        // User's physical letter size is preserved (never shrunk by display scaling).
        val wantTextPx = 16f * rawDensity * rawFont
        check(abs(probeTextPx() - wantTextPx) < 0.5f) { "text px ${probeTextPx()}, expected $wantTextPx" }

        // Native plugin view gets the scaled density AND preserves sp physical letter size.
        val pluginDensity = main { pluginText().resources.displayMetrics.density }
        val pluginSp = main { pluginText().resources.configuration.fontScale * pluginText().resources.displayMetrics.density }
        check(abs(pluginDensity - expectedUnit) < 0.05f) { "plugin density $pluginDensity, expected $expectedUnit" }
        check(abs(pluginSp - rawDensity * rawFont) < 0.1f) { "plugin sp scale $pluginSp, expected ${rawDensity * rawFont}" }

        // Turning the phone keeps the exact same display scale (no size jump on rotation).
        turn(true)
        until("rotated") { renderer.view.width > renderer.view.height }
        settle()
        val wRot = probeBoxWidth()
        check(abs(wRot - wantW) <= 2) { "rotated box width $wRot, expected $wantW" }
        turn(false)
        until("portrait again") { renderer.view.height > renderer.view.width }
        settle()

        // Runtime Display.use(.Phone) restores the phone's own size and rescales the plugin view live.
        press("Phone")
        shows("Size: Phone")
        until("phone box width") { abs((showing("Probe")!!.parent as View).width - (100f * rawDensity).roundToInt()) <= 2 }
        val phonePluginDensity = main { pluginText().resources.displayMetrics.density }
        check(abs(phonePluginDensity - rawDensity) < 0.05f) { "plugin density after .Phone $phonePluginDensity, expected $rawDensity" }
        check(abs(probeTextPx() - wantTextPx) < 0.5f) { "text px changed after .Phone: ${probeTextPx()}" }

        // Runtime Display.use(.Large) scales to 372 (within +-15%).
        press("Large")
        shows("Size: Large")
        val largeFactor = (shortPx / rawDensity / 372f).coerceIn(0.85f, 1.15f)
        val wantLargeW = (100f * rawDensity * largeFactor).roundToInt()
        until("large box width") { abs((showing("Probe")!!.parent as View).width - wantLargeW) <= 2 }
        check(abs(probeTextPx() - wantTextPx) < 0.5f) { "text px changed after .Large: ${probeTextPx()}" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "display_size, dense, large: clamps at 15 percent and keeps user letters" to {
        shows("Probe")
        val rawDensity = main { activity.resources.displayMetrics.density } // 540 dpi = 3.375 (320 dp)
        val rawFont = main { activity.resources.configuration.fontScale } // 2.0
        val wantW = (100f * rawDensity * 0.85f).roundToInt()
        val gotW = main { (showing("Probe")!!.parent as View).width }
        check(abs(gotW - wantW) <= 2) { "dense clamped box width $gotW, expected $wantW" }
        val gotText = main { (showing("Probe") as TextPart).lines!!.paragraph.style.size }
        val wantText = 16f * rawDensity * rawFont
        check(abs(gotText - wantText) < 0.5f) { "dense text px $gotText, expected $wantText" }
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "display_size, tablet: tablets keep their own display size" to {
        shows("Probe")
        val rawDensity = main { activity.resources.displayMetrics.density } // 240 dpi = 1.5 (720 dp >= 600)
        val wantW = (100f * rawDensity).roundToInt()
        val gotW = main { (showing("Probe")!!.parent as View).width }
        check(abs(gotW - wantW) <= 2) { "tablet box width $gotW, expected $wantW" }
        press("Compact")
        shows("Size: Compact")
        settle()
        same(wantW, main { (showing("Probe")!!.parent as View).width }, "tablet stays unchanged after Display.use")
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "background_android direct boot restores alarms without touching locked storage" to {
        val base = runner.targetContext
        val deDir = base.createDeviceProtectedStorageContext().noBackupFilesDir
        val ceDir = base.noBackupFilesDir
        val directFile = File(deDir, Plans.DIRECT_FILE)
        val ceFile = File(ceDir, Plans.FILE)
        directFile.delete()
        ceFile.delete()
        try {
            // Manifest declares Moments as directBootAware.
            val receiverInfo = base.packageManager.getReceiverInfo(ComponentName(base, Moments::class.java), 0)
            check(receiverInfo.directBootAware) { "Moments must be directBootAware" }

            // Populate one direct_boot job and one normal job while unlocked.
            var unlocked = true
            val ceAccessesWhileLocked = AtomicInteger()
            val guarded = object : ContextWrapper(base) {
                override fun getNoBackupFilesDir(): File {
                    if (!unlocked) {
                        ceAccessesWhileLocked.incrementAndGet()
                        throw IllegalStateException("CE storage locked")
                    }
                    return super.getNoBackupFilesDir()
                }
                override fun getFilesDir(): File {
                    if (!unlocked) {
                        ceAccessesWhileLocked.incrementAndGet()
                        throw IllegalStateException("CE storage locked")
                    }
                    return super.getFilesDir()
                }
                override fun getSharedPreferences(name: String, mode: Int): SharedPreferences {
                    if (!unlocked) {
                        ceAccessesWhileLocked.incrementAndGet()
                        throw IllegalStateException("CE storage locked")
                    }
                    return super.getSharedPreferences(name, mode)
                }
            }
            val now = System.currentTimeMillis()
            val writer = Plans.createForTest(guarded) { unlocked }
            writer.know(listOf(
                Word("background.job", "boot.DirectFuture", mapOf("direct_boot" to true, "network" to false, "charging" to false)),
                Word("background.job", "boot.DirectDue", mapOf("direct_boot" to true, "network" to false, "charging" to false)),
                Word("background.job", "boot.NormalOnly", mapOf("direct_boot" to false, "network" to false, "charging" to false)),
            ))
            writer.plan("boot.DirectFuture", now + 60 * 60_000L, false)
            writer.plan("boot.NormalOnly", now + 30 * 60_000L, false)

            // DE file mirrors ONLY direct_boot jobs and omits the script word blob.
            check(directFile.isFile) { "direct boot file should exist" }
            val mirrored = JSONObject(directFile.readText())
            check(mirrored.has("boot.DirectFuture")) { "DirectFuture missing in DE file: $mirrored" }
            check(mirrored.has("boot.DirectDue")) { "DirectDue missing in DE file: $mirrored" }
            check(!mirrored.has("boot.NormalOnly")) { "NormalOnly must not be in DE file: $mirrored" }
            check(!mirrored.getJSONObject("boot.DirectFuture").has("word")) { "word field must not be in DE file" }

            // Simulate a due moment saved in CE & DE before reboot, then reboot into Direct Boot (locked).
            val ceJson = JSONObject(ceFile.readText())
            ceJson.getJSONObject("boot.DirectDue").put("moment", now - 5_000L)
            ceFile.writeText(ceJson.toString())
            mirrored.getJSONObject("boot.DirectDue").put("moment", now - 5_000L)
            directFile.writeText(mirrored.toString())

            unlocked = false
            val rebooted = Plans.createForTest(guarded) { unlocked }
            // Simulate LOCKED_BOOT_COMPLETED while locked: must NOT touch CE storage or crash.
            rebooted.look()
            same(0, ceAccessesWhileLocked.get(), "CE storage must not be touched while locked")
            same(false, rebooted.has("boot.NormalOnly"), "has() must not touch CE while locked")
            same(0, ceAccessesWhileLocked.get(), "CE storage still untouched")

            // Now simulate USER_UNLOCKED / BOOT_COMPLETED in the same process: CE loads seamlessly and due job dispatches.
            unlocked = true
            rebooted.look()
            same(true, rebooted.has("boot.NormalOnly"), "CE plans loaded after unlock")
            same(true, rebooted.has("boot.DirectFuture"), "DirectFuture present after unlock")
            val afterCe = JSONObject(ceFile.readText())
            check(!afterCe.getJSONObject("boot.DirectDue").has("moment")) { "due moment should be dispatched after unlock" }
            // Removing all direct_boot jobs deletes the DE mirror file.
            rebooted.know(listOf(Word("background.job", "boot.NormalOnly", mapOf("direct_boot" to false, "network" to false, "charging" to false))))
            check(!directFile.exists()) { "DE file should be removed when no direct_boot jobs remain" }
        } finally {
            directFile.delete()
            ceFile.delete()
            base.getSystemService(android.app.job.JobScheduler::class.java).cancelAll()
        }
    },

    "wakes: battery exemption status and settings helper" to {
        val power = activity.getSystemService(PowerManager::class.java)
        val initial = power.isIgnoringBatteryOptimizations("drip.demo")
        // Manifest must NOT request Play-restricted REQUEST_IGNORE_BATTERY_OPTIMIZATIONS.
        val info = activity.packageManager.getPackageInfo("drip.demo", PackageManager.GET_PERMISSIONS)
        check(info.requestedPermissions?.contains("android.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS") != true) {
            "must not request REQUEST_IGNORE_BATTERY_OPTIMIZATIONS"
        }
        val intents = JobsAnswer.batterySettingsIntents("drip.demo")
        same(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS, intents[0].action, "primary settings intent")
        same(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, intents[1].action, "fallback settings intent")
        same("package:drip.demo", intents[1].dataString, "fallback package URI")

        try {
            runner.uiAutomation.executeShellCommand("dumpsys deviceidle whitelist -drip.demo").close()
            until("not exempt") { !power.isIgnoringBatteryOptimizations("drip.demo") }
            press("Battery")
            shows("battery limited")

            runner.uiAutomation.executeShellCommand("dumpsys deviceidle whitelist +drip.demo").close()
            until("exempt") { power.isIgnoringBatteryOptimizations("drip.demo") }
            press("Battery")
            shows("battery free")

            // Tapping Battery settings opens Android Settings without crashing.
            press("Battery settings")
            until("settings opened") { runner.uiAutomation.rootInActiveWindow?.packageName == "com.android.settings" }
            runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
            until("returned to app") {
                runner.uiAutomation.rootInActiveWindow?.packageName == "drip.demo" &&
                    activity.window.decorView.hasWindowFocus()
            }
            shows("battery free")
            same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
        } finally {
            val restore = if (initial) "+drip.demo" else "-drip.demo"
            runner.uiAutomation.executeShellCommand("dumpsys deviceidle whitelist $restore").close()
        }
    },
)
