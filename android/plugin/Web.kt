package drip.plugin

import java.net.URL

// For a plugin whose effect has a `host`. The engine has checked the address that a call begins with. A server can send the plugin on to
// any other, so it asks here before it goes there. What is private, such as cookies, was given for the first server alone.

/** Where a [location] sends what came [from] there. Null when it isn't on `https` like the first, or when somebody could read it in another way. */
fun sentTo(from: URL, location: String?): URL? {
    if (location.isNullOrEmpty()) return null
    if (location.any { it <= ' ' || it == '\\' || it.isISOControl() }) return null
    // Refuse scheme-without-slashes such as `https:evil.com/x`, which parsers don't read the same way.
    val colon = location.indexOf(':')
    if (colon >= 0) {
        val end = location.indexOfAny(charArrayOf('/', '?', '#'))
        if ((end < 0 || colon < end) && !location.startsWith("${from.protocol}://", true)) return null
    }
    val to = runCatching { URL(from, location) }.getOrNull() ?: return null
    if (to.userInfo != null || to.host.isEmpty() || !to.protocol.equals(from.protocol, true)) return null
    val authority = if (to.port == -1) to.host else "${to.host}:${to.port}"
    return to.takeIf { it.authority.equals(authority, true) && it.effectivePort() > 0 }
}

/** Whether it's the same host and port. */
fun sameServer(one: URL, other: URL) = one.host.equals(other.host, true) && one.effectivePort() == other.effectivePort()

/** Whether the script may reach it, as the engine reads [Call.hosts]: `whole` in crates/drip-code/src/needs.rs. */
fun URL.isOn(hosts: List<String>): Boolean {
    val name = host.lowercase()
    if (protocol != "https" || name.any { it !in 'a'..'z' && it !in '0'..'9' && it != '-' && it != '.' }) return false
    val whole = if (effectivePort() == 443) name else "$name:$port"
    return hosts.any { if (it.startsWith("*")) whole.endsWith(it.drop(1)) else whole == it }
}

private fun URL.effectivePort() = if (port != -1) port else defaultPort

/** Build only the first request with these fields. Resolve redirects against the original URL. */
fun URL.withQuery(fields: Map<String, String>): URL {
    if (fields.isEmpty()) return this
    for (pair in query?.split('&').orEmpty()) {
        val name = try {
            java.net.URLDecoder.decode(pair.substringBefore('='), "UTF-8")
        } catch (_: IllegalArgumentException) {
            throw IllegalArgumentException("The query in the address isn't valid")
        }
        require(name !in fields) { "The address already has a query named `$name`" }
    }
    fun encode(text: String) = java.net.URLEncoder.encode(text, "UTF-8").replace("+", "%20")
    val more = fields.entries.joinToString("&") { "${encode(it.key)}=${encode(it.value)}" }
    val base = toString().substringBefore('#')
    val join = when {
        query == null -> "?"
        query.isEmpty() || query.endsWith('&') -> ""
        else -> "&"
    }
    return URL(base + join + more + (ref?.let { "#$it" } ?: ""))
}
