package drip.test

import android.graphics.Bitmap
import android.view.KeyEvent
import android.view.View
import android.widget.EditText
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

/** The part that shows this text. */
private fun World.showing(text: String): View? = renderer.view.parts().firstOrNull { view ->
    view is TextPart && view.lines?.words == text || view is EditText && (view.hint?.toString() == text || view.text.toString() == text)
}

internal fun World.shows(text: String) = until("\"$text\"") { renderer.view.words().any { text in it } }

/** Taps the middle of what shows this text. */
internal fun World.press(text: String) {
    until("\"$text\"") { showing(text)?.isShown == true }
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

/** The examples of the docs, as a person uses them. Test code does the effects that have no plugin yet. */
val appTests: List<Pair<String, World.() -> Unit>> = listOf(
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
