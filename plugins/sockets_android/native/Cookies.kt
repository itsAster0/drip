package plugin.sockets_android

private const val LONGEST_COOKIE = 4096

private class Cookie(
    val name: String,
    val value: String,
    val host: String,
    val path: String,
    val wide: Boolean,
    val until: Long,
)

/** Reads the tab-separated cookie jar produced by `http_android` and builds a `Cookie` header for a `wss://` upgrade. */
internal fun cookieHeader(jar: String, host: String, path: String): String? {
    if (jar.isEmpty()) return null
    val now = System.currentTimeMillis()
    val folder = path.substringBefore('?').ifEmpty { "/" }
    val good = jar.lines().mapNotNull(::parseCookie).filter { cookie ->
        (cookie.until == 0L || cookie.until > now) &&
            (host.equals(cookie.host, true) || cookie.wide && host.endsWith(".${cookie.host}", true)) &&
            folder.isBelow(cookie.path)
    }
    return good.sortedByDescending { it.path.length }.joinToString("; ") { "${it.name}=${it.value}" }.ifEmpty { null }
}

private fun parseCookie(line: String): Cookie? {
    val parts = line.split('\t')
    if (parts.size != 7) return null
    val host = parts[0].lowercase()
    val path = parts[1]
    val wide = parts[2] == "true"
    val until = parts[4].toLongOrNull() ?: return null
    val name = parts[5]
    val value = parts[6]
    if (wide && isPublicSuffix(host)) return null
    val plain = host.isNotEmpty() && path.startsWith("/") && name.isNotEmpty() &&
        name.none { it == '=' || it == ';' || it == ' ' } && ';' !in value &&
        "$host$path$name$value".run { length <= LONGEST_COOKIE && all { it in ' '..'~' } }
    if (!plain) return null
    return Cookie(name, value, host, path, wide, until)
}

private fun String.isBelow(path: String) =
    this == path || startsWith(path) && (path.endsWith("/") || this[path.length] == '/')

private fun isIp(host: String) = ':' in host || host.all { it in '0'..'9' || it == '.' }

private fun isPublicSuffix(host: String): Boolean {
    val labels = host.split('.')
    if (labels.size < 2 || labels.any { it.isEmpty() } || isIp(host)) return true
    if (host in HOSTED_SUFFIXES) return true
    return labels.size == 2 && labels[1].length == 2 && labels[0] in COUNTRY_SECOND
}

private val COUNTRY_SECOND = setOf(
    "ac", "ad", "asn", "asso", "biz", "co", "com", "ed", "edu", "ernet", "firm", "gen", "go", "gob", "gouv",
    "gov", "govt", "gr", "health", "id", "ind", "info", "int", "k12", "lg", "ltd", "me", "mil", "mod", "msk",
    "ne", "net", "ngo", "nhs", "nic", "nom", "ong", "or", "org", "parliament", "per", "plc", "police", "pp",
    "priv", "pro", "res", "sch", "school", "sld", "soc", "spb", "state", "tm", "web",
)

private val HOSTED_SUFFIXES = setOf(
    "amazonaws.com", "appspot.com", "azurewebsites.net", "bitbucket.io", "blogspot.com", "br.com",
    "cloudapp.azure.com", "cloudapp.net", "cloudfunctions.net", "cloudfront.net", "cn.com", "co.com",
    "compute.amazonaws.com", "de.com", "deno.dev", "eu.com", "eu.org", "firebaseapp.com", "fly.dev",
    "github.io", "gitlab.io", "glitch.me", "herokuapp.com", "in.net", "jp.net", "jpn.com", "netlify.app",
    "netlify.com", "onrender.com", "pages.dev", "pythonanywhere.com", "r2.dev", "railway.app", "repl.co",
    "replit.dev", "run.app", "s3.amazonaws.com", "se.net", "storage.googleapis.com", "surge.sh", "uk.com",
    "uk.net", "us.com", "vercel.app", "web.app", "wordpress.com", "workers.dev", "za.com",
)
