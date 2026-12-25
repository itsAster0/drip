package plugin.http_android

import java.net.HttpCookie
import java.net.URL

private const val MOST = 50
private const val LONGEST = 4096

private class Cookie(
    val name: String, val value: String,
    val host: String, val path: String,
    /** Servers whose name ends with [host] get it too. */
    val wide: Boolean, val secure: Boolean,
    /** In milliseconds since 1970, or 0 when the server didn't say how long. */
    val until: Long,
)

/**
 * What servers want to hear again with the next question, such as who is signed in. The script keeps [text] and gives it back, so the plugin
 * has nothing of anybody after an answer.
 */
internal class Cookies(text: String) {
    /** The oldest first. One in each line, and what isn't from here is left out. */
    private val all = text.lines().mapNotNull(::read).toMutableList()

    val text get() = all.joinToString("\n") { it.run { "$host\t$path\t$wide\t$secure\t$until\t$name\t$value" } }

    /** For the header `Cookie`, or null. The longest path goes first, as servers expect. */
    fun of(url: URL): String? {
        val now = System.currentTimeMillis()
        val good = all.filter { cookie ->
            (cookie.until == 0L || cookie.until > now) && (!cookie.secure || url.protocol == "https") &&
                (url.host.equals(cookie.host, true) || cookie.wide && url.host.isIn(cookie.host)) && url.folder().isBelow(cookie.path)
        }
        return good.sortedByDescending { it.path.length }.joinToString("; ") { "${it.name}=${it.value}" }.ifEmpty { null }
    }

    /** Takes what the server at [url] sent as `Set-Cookie`. */
    fun hear(url: URL, header: String) {
        // Android reads the times, and leaves out what isn't right. It would take away quotes that belong to the value.
        val about = runCatching { HttpCookie.parse(header).single() }.getOrNull() ?: return
        val value = header.substringBefore(';').substringAfter('=').trim()
        val host = about.domain?.removePrefix(".")?.lowercase()
        // Nobody sets one for others, or for all of `.com`.
        if (host != null && !url.host.equals(host, true) && !('.' in host && url.host.isIn(host))) return
        val path = about.path?.takeIf { it.startsWith("/") } ?: url.folder().substringBeforeLast('/').ifEmpty { "/" }
        // Android also has an age below 0 for a date that is over.
        val ends = header.split(';').drop(1).any { it.substringBefore('=').trim().lowercase() in listOf("expires", "max-age") }
        val until = if (ends) System.currentTimeMillis() + about.maxAge.coerceIn(0, YEAR) * 1000 else 0
        val new = Cookie(about.name, value, host ?: url.host.lowercase(), path, host != null, about.secure, until)
        if (!new.isPlain()) return
        all.removeAll { it.name == new.name && it.host == new.host && it.path == new.path }
        // That's how a server takes one back.
        if (!ends || about.maxAge > 0) all += new
        if (all.size > MOST) all.removeAt(0)
    }

    private fun read(line: String): Cookie? {
        val parts = line.split('\t')
        if (parts.size != 7) return null
        val (host, path, wide, secure, until) = parts
        return Cookie(parts[5], parts[6], host, path, wide == "true", secure == "true", until.toLongOrNull() ?: return null).takeIf { it.isPlain() }
    }

    /** Nothing that would end the line, here or in the header. */
    private fun Cookie.isPlain() = "$host$path$name$value".run { length <= LONGEST && all { it in ' '..'~' } }

    private fun URL.folder() = path.ifEmpty { "/" }
    private fun String.isIn(host: String) = endsWith(".$host", true)
    private fun String.isBelow(path: String) = this == path || startsWith(path) && (path.endsWith("/") || this[path.length] == '/')

    private companion object {
        /** In seconds. A later end would be too large to count with. */
        const val YEAR = 366L * 86_400
    }
}
