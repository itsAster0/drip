package plugin.http_android

import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.OutputStream
import java.net.URLEncoder
import java.nio.charset.Charset
import java.security.SecureRandom
import plugin.http.Http
import plugin.http.Page
import plugin.http.Part
import plugin.http.Send

class HttpAnswer(private val app: App) : Http {
    override fun get(call: Tries<Page>, url: String, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, query: Map<String, String>, http_engine: Boolean) =
        fetchPage(call, url, cookies, connect, wait, redirects, answer, headers, query, http_engine) { null }

    override fun post(call: Tries<Page>, url: String, form: Map<String, String>, cookies: String, connect: Long, wait: Long, redirects: Long, answer: Long, headers: Map<String, String>, send: Send, query: Map<String, String>, http_engine: Boolean) =
        fetchPage(call, url, cookies, connect, wait, redirects, answer, headers, query, http_engine) {
            if (send == Send.Parts) form.inParts() else form.plain()
        }

    override fun upload(
        call: Tries<Page>,
        url: String,
        files: List<Part>,
        form: Map<String, String>,
        cookies: String,
        connect: Long,
        wait: Long,
        redirects: Long,
        answer: Long,
        headers: Map<String, String>,
        limit: Long,
        query: Map<String, String>,
        file_count: Long,
        http_engine: Boolean,
    ) = fetchPage(call, url, cookies, connect, wait, redirects, answer, headers, query, http_engine) {
        prepareMultipart(files, form, limit, file_count)
    }

    override fun put(
        call: Tries<Page>,
        url: String,
        file: Image,
        mime: String,
        cookies: String,
        connect: Long,
        wait: Long,
        redirects: Long,
        answer: Long,
        headers: Map<String, String>,
        limit: Long,
        query: Map<String, String>,
        http_engine: Boolean,
    ) = fetchPage(call, url, cookies, connect, wait, redirects, answer, headers, query, http_engine) {
        preparePut(file, mime, limit)
    }

    private fun fetchPage(
        call: Tries<Page>,
        url: String,
        cookies: String,
        connect: Long,
        wait: Long,
        redirects: Long,
        answer: Long,
        headers: Map<String, String>,
        query: Map<String, String>,
        httpEngine: Boolean,
        makeBody: () -> Body?,
    ) = call.work {
        var body: Body? = null
        try {
            body = makeBody()
            call.done(ask(app.context, call, url, body, answer.toInt(), cookies, connect.toInt(), wait.toInt(), redirects.toInt(), headers, query, httpEngine).page())
        } catch (error: Broken) {
            call.fail(error.why)
        } finally {
            body?.close()
        }
    }

    private fun Map<String, String>.plain() = BytesBody(
        "application/x-www-form-urlencoded",
        entries.joinToString("&") { (name, value) -> "${name.encoded()}=${value.encoded()}" }.toByteArray(),
    )

    private fun Map<String, String>.inParts(): BytesBody {
        val between = newBoundary()
        val parts = entries.joinToString("") { (name, value) ->
            "--$between\r\nContent-Disposition: form-data; name=\"${name.quoted()}\"\r\n\r\n$value\r\n"
        }
        return BytesBody("multipart/form-data; boundary=$between", "$parts--$between--\r\n".toByteArray(Charsets.UTF_8))
    }

    private fun prepareMultipart(files: List<Part>, form: Map<String, String>, limit: Long, count: Long): Body {
        if (files.isEmpty()) throw Broken(Error.Failed("Give between 1 and $count files"))
        if (files.size > count) throw Broken(Error.Failed("Send at most $count files at a time"))
        val between = newBoundary()
        val textPrefix = buildString {
            for ((name, value) in form) {
                append("--").append(between).append("\r\n")
                append("Content-Disposition: form-data; name=\"").append(name.quoted()).append("\"\r\n\r\n")
                append(value).append("\r\n")
            }
        }.toByteArray(Charsets.UTF_8)
        val closing = "--$between--\r\n".toByteArray(Charsets.UTF_8)
        val opened = ArrayList<PreparedFile>(files.size)
        var totalFileBytes = 0L
        try {
            for (part in files) {
                if (part.field.isEmpty()) throw Broken(Error.Failed("Each file needs a field name"))
                if (!validMime(part.mime)) throw Broken(Error.Failed("The file type isn't valid"))
                val (stream, size) = openFile(part.file.path)
                val header = buildString {
                    append("--").append(between).append("\r\n")
                    append("Content-Disposition: form-data; name=\"").append(part.field.quoted())
                    append("\"; filename=\"").append(part.name.quoted(isFileName = true)).append("\"\r\n")
                    append("Content-Type: ").append(part.mime).append("\r\n\r\n")
                }.toByteArray(Charsets.UTF_8)
                opened += PreparedFile(header, stream, size)
                if (size > limit - totalFileBytes) {
                    throw Broken(Error.Failed("Files are too large (at most ${formatSize(limit)})"))
                }
                totalFileBytes += size
            }
        } catch (error: Throwable) {
            opened.forEach(PreparedFile::close)
            throw error
        }
        return MultipartBody("multipart/form-data; boundary=$between", textPrefix, opened, closing)
    }

    private fun preparePut(file: Image, mime: String, limit: Long): Body {
        if (!validMime(mime)) throw Broken(Error.Failed("The file type isn't valid"))
        val (stream, size) = openFile(file.path)
        if (size > limit) {
            runCatching { stream.close() }
            throw Broken(Error.Failed("Files are too large (at most ${formatSize(limit)})"))
        }
        return FileBody(mime, PreparedFile(ByteArray(0), stream, size))
    }

    private fun openFile(path: String): Pair<FileInputStream, Long> {
        if (path.isEmpty()) throw Broken(Error.Failed("The file is no longer available"))
        val file = File(path)
        if (!file.isAbsolute || !file.isFile || !file.canRead()) {
            throw Broken(Error.Failed("The file is no longer available"))
        }
        return try {
            val stream = FileInputStream(file)
            val size = try {
                stream.channel.size()
            } catch (error: IOException) {
                runCatching { stream.close() }
                throw error
            }
            stream to size
        } catch (_: IOException) {
            throw Broken(Error.Failed("The file is no longer available"))
        }
    }

    /** Escapes characters that could close a quoted parameter or break out of a MIME header line. */
    private fun String.quoted(isFileName: Boolean = false): String {
        val raw = if (isFileName) ifEmpty { "file" } else this
        return buildString(raw.length) {
            for (ch in raw) {
                val code = ch.code
                when {
                    ch == '"' -> append("%22") // fixed: percent encoding of a quote
                    ch == '\r' -> append("%0D")
                    ch == '\n' -> append("%0A")
                    ch == '\\' -> append("%5C")
                    isFileName && ch == '/' -> append('_')
                    code < 0x20 || code == 0x7F -> {
                        append('%')
                        append(HEX_UPPER[code ushr 4]) // fixed: high hex digit
                        append(HEX_UPPER[code and 0x0F])
                    }
                    else -> append(ch)
                }
            }
        }
    }

    private fun String.encoded() = URLEncoder.encode(this, "UTF-8")

    /** The server says how it wrote the text. One that this phone doesn't know is read as UTF-8. */
    private fun Answered.page(): Page {
        val name = CHARSET.find(type)?.groupValues?.get(1) ?: ""
        val charset = runCatching { Charset.forName(name) }.getOrDefault(Charsets.UTF_8)
        return Page(String(body, charset), status.toLong(), cookies, url)
    }

    private class PreparedFile(
        val header: ByteArray,
        val stream: FileInputStream,
        val length: Long,
    ) {
        fun close() {
            runCatching { stream.close() }
        }
    }

    private class MultipartBody(
        override val type: String,
        private val textPrefix: ByteArray,
        private val files: List<PreparedFile>,
        private val closing: ByteArray,
    ) : Body {
        override val method = "POST"
        override val length: Long = run {
            var total = textPrefix.size.toLong() + closing.size.toLong()
            for (part in files) total += part.header.size.toLong() + part.length + CRLF.size.toLong()
            total
        }

        override fun writeTo(out: OutputStream, cancelled: () -> Boolean) {
            if (cancelled()) throw IOException("cancelled")
            if (textPrefix.isNotEmpty()) out.write(textPrefix)
            val buffer = ByteArray(CHUNK)
            for (part in files) {
                if (cancelled()) throw IOException("cancelled")
                out.write(part.header)
                streamExact(part, buffer, out, cancelled)
                out.write(CRLF)
            }
            if (cancelled()) throw IOException("cancelled")
            out.write(closing)
        }

        override fun close() = files.forEach(PreparedFile::close)
    }

    private class FileBody(
        override val type: String,
        private val file: PreparedFile,
    ) : Body {
        override val method = "PUT"
        override val length: Long get() = file.length

        override fun writeTo(out: OutputStream, cancelled: () -> Boolean) {
            streamExact(file, ByteArray(CHUNK), out, cancelled)
        }

        override fun close() = file.close()
    }

    private companion object {
        const val CHUNK = 65_536 // fixed: streaming buffer only
        const val HEX_UPPER = "0123456789ABCDEF"
        const val HEX_LOWER = "0123456789abcdef"
        val CRLF = byteArrayOf('\r'.code.toByte(), '\n'.code.toByte())
        val MIME = Regex("[a-zA-Z0-9][a-zA-Z0-9!#$&^_.+-]*/[a-zA-Z0-9][a-zA-Z0-9!#$&^_.+-]*")
        val CHARSET = Regex("""(?:^|;)\s*charset\s*=\s*"?([^";\s]+)""", RegexOption.IGNORE_CASE)
        val RANDOM = SecureRandom()

        fun validMime(value: String) = value.length <= 127 && MIME.matches(value) // fixed: no registered type is longer

        fun newBoundary(): String {
            val bytes = ByteArray(24) // fixed: random multipart boundary entropy
            RANDOM.nextBytes(bytes)
            val hex = CharArray(bytes.size * 2)
            for (i in bytes.indices) {
                val v = bytes[i].toInt() and 0xFF
                hex[i * 2] = HEX_LOWER[v ushr 4] // fixed: high hex digit
                hex[i * 2 + 1] = HEX_LOWER[v and 0x0F]
            }
            return "----drip${String(hex)}"
        }

        fun streamExact(part: PreparedFile, buffer: ByteArray, out: OutputStream, cancelled: () -> Boolean) {
            // Rewind in case a same-host 307/308 redirect sends the body again.
            part.stream.channel.position(0)
            var remaining = part.length
            while (remaining > 0L) {
                if (cancelled()) throw IOException("cancelled")
                val want = minOf(buffer.size.toLong(), remaining).toInt()
                val read = part.stream.read(buffer, 0, want)
                if (read <= 0) throw IOException("file ended early")
                out.write(buffer, 0, read)
                remaining -= read
            }
        }

        fun formatSize(bytes: Long): String = when {
            bytes >= (1L shl 20) && bytes % (1L shl 20) == 0L -> "${bytes ushr 20} MB" // fixed: bytes per MiB
            bytes >= (1L shl 10) && bytes % (1L shl 10) == 0L -> "${bytes ushr 10} KB" // fixed: bytes per KiB
            else -> "$bytes B"
        }
    }
}
