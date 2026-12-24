package plugin.http_android

import drip.plugin.App
import drip.plugin.Tries
import java.net.URLEncoder
import java.nio.charset.Charset
import plugin.http.Http
import plugin.http.Page

private const val MOST = 8_000_000

class HttpAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Http {
    override fun get(call: Tries<Page>, url: String, cookies: String) = answer(call, url, null, cookies)

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String) {
        val body = form.entries.joinToString("&") { (name, value) -> "${name.encoded()}=${value.encoded()}" }
        answer(call, url, body.toByteArray(), cookies)
    }

    private fun answer(call: Tries<Page>, url: String, form: ByteArray?, cookies: String) = call.work {
        try {
            call.done(ask(call, url, form, MOST, cookies).page())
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
