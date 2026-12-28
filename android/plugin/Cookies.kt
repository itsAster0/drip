package drip.plugin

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
 * What servers want to hear again with the next question, such as who is signed in. The script keeps [text] and gives it back, so a plugin
 * has nothing of anybody after an answer. Every plugin that asks a server reads and writes it with this, so what one of them got is good for
 * all of them.
 */
class Cookies(text: String) {
    /** The oldest first. One in each line, and what isn't from here is left out. */
    private val all = text.lines().mapNotNull(::read).toMutableList()

    /** Whether there are none, or none that could be read. */
    val isEmpty get() = all.isEmpty()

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
        val domain = about.domain?.removePrefix(".")?.lowercase()
        val (host, wide) = when {
            domain == null -> url.host.lowercase() to false
            isPublicSuffix(domain) -> {
                if (!url.host.equals(domain, true)) return
                url.host.lowercase() to false
            }
            url.host.equals(domain, true) -> domain to true
            !isIp(url.host) && url.host.isIn(domain) -> domain to true
            else -> return
        }
        val path = about.path?.takeIf { it.startsWith("/") } ?: url.folder().substringBeforeLast('/').ifEmpty { "/" }
        // Android also has an age below 0 for a date that is over.
        val ends = header.split(';').drop(1).any { it.substringBefore('=').trim().lowercase() in listOf("expires", "max-age") }
        val until = if (ends) System.currentTimeMillis() + about.maxAge.coerceIn(0, YEAR) * 1000 else 0
        val new = Cookie(about.name, value, host, path, wide, about.secure, until)
        if (!new.isPlain()) return
        all.removeAll { it.name == new.name && it.host == new.host && it.path == new.path }
        // That's how a server takes one back.
        if (!ends || about.maxAge > 0) all += new
        if (all.size > MOST) all.removeAt(0)
    }

    private fun read(line: String): Cookie? {
        val parts = line.split('\t')
        if (parts.size != 7) return null
        val (host, path, wideText, secure, until) = parts
        val wide = wideText == "true"
        if (wide && isPublicSuffix(host.lowercase())) return null
        return Cookie(parts[5], parts[6], host.lowercase(), path, wide, secure == "true", until.toLongOrNull() ?: return null).takeIf { it.isPlain() }
    }

    /** Nothing that would end the line, here or in the header. */
    private fun Cookie.isPlain() = host.isNotEmpty() && path.startsWith("/") && name.isNotEmpty() &&
        name.none { it == '=' || it == ';' || it == ' ' } && ';' !in value &&
        "$host$path$name$value".run { length <= LONGEST && all { it in ' '..'~' } }

    private fun isIp(host: String) = ':' in host || host.all { it in '0'..'9' || it == '.' }

    /** Refuses single labels, IP addresses, common country second-level registries and shared hosting suffixes. */
    private fun isPublicSuffix(host: String): Boolean {
        val labels = host.split('.')
        if (labels.size < 2 || labels.any { it.isEmpty() } || isIp(host)) return true
        if (host in HOSTED_SUFFIXES) return true
        return labels.size == 2 && labels[1].length == 2 && labels[0] in COUNTRY_SECOND
    }

    private fun URL.folder() = path.ifEmpty { "/" }
    private fun String.isIn(host: String) = endsWith(".$host", true)
    private fun String.isBelow(path: String) = this == path || startsWith(path) && (path.endsWith("/") || this[path.length] == '/')

    private companion object {
        /** In seconds. A later end would be too large to count with. */
        const val YEAR = 366L * 86_400

        val COUNTRY_SECOND = setOf(
            "ac", "ad", "asn", "asso", "biz", "co", "com", "ed", "edu", "ernet", "firm", "gen", "go", "gob", "gouv",
            "gov", "govt", "gr", "health", "id", "ind", "info", "int", "k12", "lg", "ltd", "me", "mil", "mod", "msk",
            "ne", "net", "ngo", "nhs", "nic", "nom", "ong", "or", "org", "parliament", "per", "plc", "police", "pp",
            "priv", "pro", "res", "sch", "school", "sld", "soc", "spb", "state", "tm", "web",
        )

        val HOSTED_SUFFIXES = setOf(
            "amazonaws.com", "appspot.com", "azurewebsites.net", "bitbucket.io", "blogspot.com", "br.com",
            "cloudapp.azure.com", "cloudapp.net", "cloudfunctions.net", "cloudfront.net", "cn.com", "co.com",
            "compute.amazonaws.com", "de.com", "deno.dev", "eu.com", "eu.org", "firebaseapp.com", "fly.dev",
            "github.io", "gitlab.io", "glitch.me", "herokuapp.com", "in.net", "jp.net", "jpn.com", "netlify.app",
            "netlify.com", "onrender.com", "pages.dev", "pythonanywhere.com", "r2.dev", "railway.app", "repl.co",
            "replit.dev", "run.app", "s3.amazonaws.com", "se.net", "storage.googleapis.com", "surge.sh", "uk.com",
            "uk.net", "us.com", "vercel.app", "web.app", "wordpress.com", "workers.dev", "za.com",
        )
    }
}
