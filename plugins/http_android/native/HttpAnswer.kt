package plugin.http_android

import drip.plugin.App
import drip.plugin.Tries
import java.net.URLEncoder
import java.nio.charset.Charset
import java.util.UUID
import plugin.http.Http
import plugin.http.Page
import plugin.http.Send

class HttpAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Http {
    override fun get(call: Tries<Page>, url: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>) =
        fetchPage(call, url, null, cookies, connect, wait, redirects, answer, headers)

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, send: Send) {
        val body = if (send == Send.Parts) form.inParts() else form.plain()
        fetchPage(call, url, body, cookies, connect, wait, redirects, answer, headers)
    }

    private fun fetchPage(call: Tries<Page>, url: String, form: Form?, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>) = call.work {
        try {
            call.done(ask(call, url, form, answer.toInt(), cookies, connect.toInt(), wait.toInt(), redirects.toInt(), headers).page())
        } catch (error: Broken) {
            call.fail(error.why)
        }
    }

    private fun Map<String, String>.plain() = Form(
        "application/x-www-form-urlencoded",
        entries.joinToString("&") { (name, value) -> "${name.encoded()}=${value.encoded()}" }.toByteArray(),
    )

    private fun Map<String, String>.inParts(): Form {
        // It can't be guessed, so no value can end its part by itself.
        val between = "----drip${UUID.randomUUID().toString().replace("-", "")}"
        val parts = entries.joinToString("") { (name, value) ->
            "--$between\r\nContent-Disposition: form-data; name=\"${name.quoted()}\"\r\n\r\n$value\r\n"
        }
        return Form("multipart/form-data; boundary=$between", "$parts--$between--\r\n".toByteArray())
    }

    /** As browsers do. */
    private fun String.quoted() = replace("\"", "%22").replace("\r", "%0D").replace("\n", "%0A")

    private fun String.encoded() = URLEncoder.encode(this, "UTF-8")

    /** The server says how it wrote the text. One that this phone doesn't know is read as UTF-8. */
    private fun Answered.page(): Page {
        val name = type.substringAfter("charset=", "").substringBefore(';').trim(' ', '"')
        val charset = runCatching { Charset.forName(name) }.getOrDefault(Charsets.UTF_8)
        return Page(String(body, charset), status.toLong(), cookies, url)
    }
}
