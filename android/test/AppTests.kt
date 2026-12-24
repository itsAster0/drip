package drip.test

import android.graphics.Bitmap
import android.graphics.Rect
import android.view.KeyEvent
import android.view.View
import android.widget.EditText
import android.widget.TextView
import drip.demo.DemoActivity
import drip.engine.Engine
import drip.engine.Record
import drip.renderer.BoxPart
import drip.renderer.TextPart
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

/** Writes what the app shows into the folder that `tools/android-test` copies from. */
internal fun World.shot(name: String) {
    val folder = File(runner.targetContext.getExternalFilesDir(null), "shots").apply { mkdirs() }
    settle()
    // With the bars and the keyboard, as a person sees it. They come in with a motion.
    Thread.sleep(400)
    File(folder, "$name.png").outputStream().use { runner.uiAutomation.takeScreenshot().compress(Bitmap.CompressFormat.PNG, 100, it) }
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
            node.stateDescription?.let { "state=$it" },
            node.hintText?.let { "hint=$it" },
        )
        "${node.className.toString().substringAfterLast('.')} \"${node.contentDescription ?: node.text ?: ""}\" ${state.joinToString(" ")}".trim()
    }
    File(runner.targetContext.getExternalFilesDir(null), "shots/$name.txt").writeText(lines.joinToString("\n"))
    return lines
}

/** The part that shows this text. */
private fun World.showing(text: String): View? = renderer.view.parts().firstOrNull { view ->
    view is TextPart && view.lines?.words == text || view is EditText && (view.hint?.toString() == text || view.text.toString() == text)
}

internal fun World.shows(text: String) = until("\"$text\"") { renderer.view.words().any { text in it } }

/** Taps the middle of what shows this text. Scrolls there first, as a person would. */
internal fun World.press(text: String) {
    until("\"$text\"") { showing(text)?.isShown == true }
    main { showing(text)!!.run { requestRectangleOnScreen(Rect(0, 0, width, height), true) } }
    settle()
    val (x, y) = main {
        val view = showing(text)!!
        val at = IntArray(2).also(view::getLocationInWindow)
        at[0] + view.width / 2 to at[1] + view.height / 2
    }
    tap(x, y)
}

internal fun World.write(text: String, into: String) {
    press(into)
    until("the focus") { renderer.view.parts().any { it is EditText && it.hasFocus() } }
    type(text)
}

/** What a `T!` gives: it went well, the zeros of an error, and the value. */
private fun good(value: Any?) = listOf(false, 0, null, "", value)
private val offline = listOf(true, 0, null, "", null)
private fun page(body: String, status: Int = 200) = good(Record(listOf(body, status)))

/** Answers as VTOP does, and notes what was asked. */
class Vtop {
    val asked = CopyOnWriteArrayList<String>()

    @Volatile
    var online = true

    @Volatile
    var code = "123456"

    fun answer(engine: Engine, call: Long, effect: String, inputs: List<Any?>) {
        val path = (inputs.firstOrNull() as? String)?.removePrefix("https://vtop.vitap.ac.in") ?: ""
        asked += "$effect $path"
        // As a plugin does: on a thread of its own, and later.
        Thread {
            Thread.sleep(50)
            engine.answer(call, if (online) results(effect, path, inputs) else offline)
        }.start()
    }

    private fun results(effect: String, path: String, inputs: List<Any?>): List<Any?> = when {
        effect == "captcha.Captcha.read" -> good("ABCDEF")
        path == "/vtop/login" -> page("code")
        path == "/vtop/otp" -> if ((inputs[1] as Map<*, *>)["otpCode"] == code) page("in") else page("That code is wrong", 403)
        path == "/attendance" -> page(COURSES)
        else -> page("a picture", 401)
    }

    private companion object {
        val COURSES = """
            Compilers|Dr. Rao|9|10|90|theory
            Operating Systems|Dr. Sen|5|10|50|theory
            Physics Lab|Dr. Iyer|11|14|79|lab
            Discrete Mathematics|Dr. Khan|30|40|75|theory
            Computer Networks|Dr. Bose|0|0||theory
        """.trimIndent()
    }
}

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

/** Goes through the whole kit and leaves a picture of each page. */
private fun World.kit(name: String) {
    shows("The kit")
    shot("$name-1")
    val controls = said("$name-1")
    for (line in listOf(
        "Switch \"Always on\" on disabled", "CheckBox \"I agree to the terms of the library\" clickable on",
        "SeekBar \"How loud\" state=50%", "ProgressBar \"Loaded\" state=50%",
    )) check(line in controls) { "no $line in\n${controls.joinToString("\n")}" }
    // In the order of reading, also from right to left.
    val sizes = controls.filter { it.startsWith("RadioButton") }.map { it.split('"')[1] }
    same(listOf("Only small ones", "Small", "Medium", "Large"), sizes)
    named(controls)
    whole()
    press("Save")
    shows("Saved")
    shot("$name-2")
    press("Shapes")
    shows("Good news")
    shot("$name-3")
    val shapes = said("$name-3")
    check(shapes.none { "\"AK\"" in it }) { "the letters of a picture are read" }
    named(shapes)
    whole()
    press("People")
    shows("Alan Turing")
    for (over in listOf("Dialog", "Sheet", "Menu")) {
        val inside = mapOf("Dialog" to "Delete it?", "Sheet" to "A sheet", "Menu" to "Rename").getValue(over)
        press(over)
        shows(inside)
        shot("$name-$over".lowercase())
        val lines = said("$name-$over".lowercase())
        check(lines.none { "\"The kit\"" in it || "Turing" in it }) { "what is behind is read:\n${lines.joinToString("\n")}" }
        named(lines)
        key(KeyEvent.KEYCODE_BACK)
        until("the end of the $over") { renderer.view.words().none { inside in it } }
    }
    press("Alan Turing")
    shows("Close")
    press("Close")
    shows("Ada Lovelace")
    same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
}

/** The examples of the docs, as a person uses them. Test code does the effects that have no plugin yet. */
val appTests: List<Pair<String, World.() -> Unit>> = listOf(
    "kit: every part, as a person sees it" to { kit("kit") },
    "kit, dark, large: every part, as a person sees it" to { kit("kit-dark-large") },
    "kit, mirrored: every part, as a person sees it" to { kit("kit-mirrored") },

    "signin: a person signs in with a code" to {
        val vtop = runner.vtop
        shows("Sign in to VTOP")
        // `autofocus` opens the keyboard for the first field.
        until("the focus") { renderer.view.parts().any { it is EditText && it.hasFocus() } }
        shot("signin-empty")
        type("23BCE0001")
        write("secret", "Password")
        shot("signin-typed")
        press("Sign in")
        shows("Enter the code from your email")
        until("the focus on the code") { renderer.view.parts().any { it is EditText && it.hasFocus() } }
        type("111111")
        press("Sign in")
        shows("That code is wrong")
        shot("signin-code")
        vtop.code = "111111"
        press("Sign in")
        shows("Signed in as 23BCE0001")
        // The page has no field any more.
        if (android.os.Build.VERSION.SDK_INT >= 30) until("the end of the keyboard") {
            !renderer.view.rootWindowInsets.isVisible(android.view.WindowInsets.Type.ime())
        }
        shot("signin-home")
        same("http.Http.get /vtop/open/page", vtop.asked.first())
        same(emptyList<String>(), DemoActivity.troubles.toList(), "troubles")
    },

    "signin: what is private is in no file as it is" to {
        write("23BCE0001", "Registration number")
        write("hunter2hunter2", "Password")
        press("Sign in")
        shows("Enter the code from your email")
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
        val key = File(runner.targetContext.filesDir, "vault")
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

    "signin: an answer comes to the new activity" to {
        write("23BCE0001", "Registration number")
        write("secret", "Password")
        press("Sign in")
        recreate()
        shows("Enter the code from your email")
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
        // In an app of a developer it says more.
        same(null, main { page().firstOrNull { it is TextView && "Range" in it.text } })
        main { part("Try again")!!.performClick() }
        until("the app") { activity.renderer.view.isAttachedToWindow && activity.renderer.view.words() == listOf("Start 2") }
        key(KeyEvent.KEYCODE_BACK)
        until("the end") { finishing }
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
)
