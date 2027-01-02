package plugin.stand_in

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.util.concurrent.CopyOnWriteArrayList
import plugin.http.Http
import plugin.http.Page
import plugin.http.Part
import plugin.http.PrivatePage
import plugin.http.Send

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
    override fun get(call: Tries<Page>, url: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, query: Map<String, String>, http_engine: Boolean) = this.answer(call, "get", url) { path ->
        when (path) {
            "/attendance" -> said(COURSES, 200, "")
            "/vtop/open/page" -> said("a picture", 401, "a visitor")
            // For the app in `samples/phone`.
            "https://marks.example.com/marks" -> said(MARKS, 200, "")
            // For `report.drip`.
            "https://campus.example.com/courses" -> said((1..150).joinToString("\n") { "Course $it|${it * 7 % 100}" }, 200, "")
            // For `stays.drip`.
            "https://tickets.in.example/passes" -> said("Seat 14A — Gate B3", 200, "")
            "https://tickets.in.example/news" -> said("Lounge open until 22:00", 200, "")
            else -> said("a picture", 401, "")
        }
    }

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, send: Send, query: Map<String, String>, http_engine: Boolean) = this.answer(call, "post", url, form["id"]) { path ->
        when {
            // For the app in `samples/phone/notes.drip`.
            path == "https://notes.example.com/notes" -> said("", 200, "").also { Vtop.notes += form["text"]!! }
            path == "https://campus.example.com/login" -> said("welcome", 200, "session-$SECRET")
            path == "/vtop/login" && cookies == "a visitor" -> said("code", 200, "waits for a code")
            cookies != "waits for a code" -> said("Who are you?", 401, "")
            path == "/vtop/otp" && form["otpCode"] == Vtop.code -> said("in", 200, "signed in")
            path == "/vtop/otp" -> said("That code is wrong", 403, cookies)
            else -> said("a picture", 401, "")
        }
    }

    override fun post_json(call: Tries<Page>, url: String, body: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, query: Map<String, String>, http_engine: Boolean) =
        this.answer(call, "post_json", url) { said(body, 200, cookies) }

    override fun upload(call: Tries<Page>, url: String, files: List<Part>, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, limit: Long, query: Map<String, String>, file_count: Long, http_engine: Boolean) =
        this.answer(call, "upload", url) { said("uploaded ${files.size}", 200, cookies) }

    override fun put(call: Tries<Page>, url: String, file: Image, mime: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, limit: Long, query: Map<String, String>, http_engine: Boolean) =
        this.answer(call, "put", url) { said("put $mime", 200, cookies) }

    override fun request(
        call: Tries<PrivatePage>,
        url: String,
        method: String,
        body: String,
        content_type: String,
        cookies: String,
        connect: Long,
        wait: Long,
        redirects: Long,
        answer: Long,
        headers: Map<String, String>,
        query: Map<String, String>,
        private_body: Boolean,
        extract_private: List<String>,
        http_engine: Boolean,
    ) {
        val path = url.removePrefix("https://vtop.vitap.ac.in")
        Vtop.asked += "request $path"
        call.work {
            Thread.sleep(Vtop.delay)
            if (Vtop.online) {
                call.done(
                    PrivatePage(
                        status = 200,
                        body = if (private_body) "" else body,
                        secret_body = if (private_body) body else "",
                        secrets = emptyMap(),
                        cookies = cookies,
                        url = "",
                    )
                )
            } else {
                call.fail(Error.Offline)
            }
        }
    }

    private fun said(body: String, status: Long, cookies: String) = Page(body, status, cookies, "")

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
