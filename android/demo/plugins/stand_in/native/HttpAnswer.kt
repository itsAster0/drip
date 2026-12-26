package plugin.stand_in

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import java.util.concurrent.CopyOnWriteArrayList
import plugin.http.Http
import plugin.http.Page

/** What a test can change, and what was asked. */
object Vtop {
    val asked = CopyOnWriteArrayList<String>()

    /** The `id` of each note that somebody tried to send, and the text of those that came here. */
    val tried = CopyOnWriteArrayList<String>()
    val notes = CopyOnWriteArrayList<String>()

    @Volatile
    var online = true

    @Volatile
    var code = "123456"

    /** How long an answer takes, in milliseconds. */
    @Volatile
    var delay = 50L

    fun reset() {
        asked.clear()
        tried.clear()
        notes.clear()
        online = true
        code = "123456"
    }
}

/** Answers as VTOP does. */
class HttpAnswer(@Suppress("unused") private val app: App) : Http {
    override fun get(call: Tries<Page>, url: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long) = this.answer(call, "get", url) { path ->
        when (path) {
            "/attendance" -> Page(COURSES, 200, "")
            "/vtop/open/page" -> Page("a picture", 401, "a visitor")
            // For the app in `samples/phone`.
            "https://marks.example.com/marks" -> Page(MARKS, 200, "")
            // For `report.drip`.
            "https://campus.example.com/courses" -> Page((1..150).joinToString("\n") { "Course $it|${it * 7 % 100}" }, 200, "")
            else -> Page("a picture", 401, "")
        }
    }

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long) = this.answer(call, "post", url, form["id"]) { path ->
        when {
            // For the app in `samples/phone/notes.drip`.
            path == "https://notes.example.com/notes" -> Page("", 200, "").also { Vtop.notes += form["text"]!! }
            path == "https://campus.example.com/login" -> Page("welcome", 200, "session-$SECRET")
            path == "/vtop/login" && cookies == "a visitor" -> Page("code", 200, "waits for a code")
            cookies != "waits for a code" -> Page("Who are you?", 401, "")
            path == "/vtop/otp" && form["otpCode"] == Vtop.code -> Page("in", 200, "signed in")
            path == "/vtop/otp" -> Page("That code is wrong", 403, cookies)
            else -> Page("a picture", 401, "")
        }
    }

    private fun answer(call: Tries<Page>, what: String, url: String, id: String? = null, page: (String) -> Page) {
        val path = url.removePrefix("https://vtop.vitap.ac.in")
        Vtop.asked += "$what $path"
        if (id != null) Vtop.tried += id
        call.work {
            Thread.sleep(Vtop.delay)
            if (Vtop.online) call.done(page(path)) else call.fail(Error.Offline)
        }
    }

    private companion object {
        const val MARKS = "<table id=marks><tr><th>Course<th>Points<tr><td>Compilers<td>9 / 10<tr><td>Physics<td>7 / 10</table>"
        val COURSES = """
            Compilers|Dr. Rao|9|10|90|theory
            Operating Systems|Dr. Sen|5|10|50|theory
            Physics Lab|Dr. Iyer|11|14|79|lab
            Discrete Mathematics|Dr. Khan|30|40|75|theory
            Computer Networks|Dr. Bose|0|0||theory
        """.trimIndent()
    }
}
