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
