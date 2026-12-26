package plugin.http_android

import drip.plugin.App
import drip.plugin.Tries
import java.net.URLEncoder
import java.nio.charset.Charset
import plugin.http.Http
import plugin.http.Page

class HttpAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Http {
    override fun get(call: Tries<Page>, url: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long) = fetchPage(call, url, null, cookies, connect, wait, redirects, answer)

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long) {
        val body = form.entries.joinToString("&") { (name, value) -> "${name.encoded()}=${value.encoded()}" }
        fetchPage(call, url, body.toByteArray(), cookies, connect, wait, redirects, answer)
    }

    private fun fetchPage(call: Tries<Page>, url: String, form: ByteArray?, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long) = call.work {
        try {
            call.done(ask(call, url, form, answer.toInt(), cookies, connect.toInt(), wait.toInt(), redirects.toInt()).page())
        } catch (error: Broken) {
            call.fail(error.why)
        }
    }

    private fun String.encoded() = URLEncoder.encode(this, "UTF-8")

    /** The server says how it wrote the text. One that this phone doesn't know is read as UTF-8. */
    private fun Answered.page(): Page {
        val name = type.substringAfter("charset=", "").substringBefore(';').trim(' ', '"')
        val charset = runCatching { Charset.forName(name) }.getOrDefault(Charsets.UTF_8)
        return Page(String(body, charset), status.toLong(), cookies)
    }
}
