package plugin.downloads_android

import android.webkit.MimeTypeMap
import drip.plugin.Cookies
import java.net.URLConnection
import java.text.BreakIterator

/** Why a call can't begin. The text names no value, because one may be private. */
internal class Wrong(why: String) : Exception(why)

// What a header may be.

private val PRIVATE = setOf("authorization", "proxy-authorization")
private val OURS = setOf(
    "host", "content-length", "transfer-encoding", "connection", "keep-alive", "proxy-connection", "te", "trailer", "upgrade", "expect",
    // What this plugin says itself.
    "range", "if-range", "accept-encoding", "content-type",
)

/** Throws [Wrong] for a header that would say something else to the server than what the script wrote, or a secret one in the wrong place. */
internal fun check(headers: Map<String, String>, secret: Map<String, String>, cookies: String) {
    val seen = HashSet<String>()
    for ((all, isSecret) in listOf(headers to false, secret to true)) for ((name, value) in all) {
        val small = name.lowercase()
        // fixed: HTTP header names use ASCII digits
        if (name.isEmpty() || !name.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "!#$%&'*+-.^_`|~" }) {
            throw Wrong("This isn't the name of a header")
        }
        if (small in OURS) throw Wrong("The header `$name` can't be set")
        if (small == "cookie") throw Wrong("The header `$name` is private, so it belongs in `cookies`")
        if (small in PRIVATE && !isSecret) throw Wrong("The header `$name` is private, so it belongs in `secret_headers`")
        if (!seen.add(small)) throw Wrong("The header `$name` is there twice")
        if (!isValue(value)) throw Wrong("The header `$name` has a character that no header can have")
    }
    // The text of a header has no server and no end, so it could go to the wrong one.
    if (cookies.isNotBlank() && Cookies(cookies).isEmpty) throw Wrong("`cookies` isn't what `Http` gave as `page.cookies`")
}

/** A line break would begin another header. Android refuses the other ones in a message that has the value in it. */
private fun isValue(text: String) = text.all { it == '\t' || it in ' '..'~' }

// What a file may be called.

/**
 * A name that is safe on every phone and says what the user expects. It never leads into another folder, is never hidden, and has nothing in it
 * that makes `exe.pdf` look like `fdp.exe`.
 */
/** In bytes. Android puts up to 30 before and after it, and no name has more than 255. */
private const val LONGEST = 180 // fixed: see above

internal fun fileName(wanted: String, type: String?): String {
    val name = clean(wanted)
    val last = name.substringAfterLast('.', "")
    val known = typeOf(last) != null
    // Older versions of Android don't know `gz`. `Notes for week 3.5` has no type at its end.
    // fixed: longer ends are rarely ones, and digits alone are none
    val end = if (known || last.length in 2..5 && last.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' } && last.any { it > '9' }) ".$last" else ""
    val more = if (known || type == null) null else MimeTypeMap.getSingleton().getExtensionFromMimeType(type)
    return shortened(name.dropLast(end.length).ifEmpty { "file" }, if (more == null) end else "$end.$more")
}

/** For a folder with the name of the app. */
internal fun folderName(app: String) = shortened(clean(app).ifEmpty { "app" }, "")

private fun clean(text: String): String {
    val good = StringBuilder()
    for (point in text.codePoints().toArray()) when {
        // Two letters of some languages only stand together with these.
        point == 0x200C || point == 0x200D -> good.appendCodePoint(point)
        point < 128 && point.toChar() in "/\\:*?\"<>|" -> good.append('_') // fixed: ASCII punctuation
        else -> when (Character.getType(point).toByte()) {
            Character.CONTROL, Character.FORMAT, Character.LINE_SEPARATOR, Character.PARAGRAPH_SEPARATOR, Character.SURROGATE -> {}
            else -> good.appendCodePoint(point)
        }
    }
    return good.toString().replace(Regex("\\.{2,}"), ".").trim { it.isWhitespace() || it == '.' }
}

/** Ends before what the reader sees as one character, and not in the middle of it. */
private fun shortened(name: String, end: String): String {
    val most = LONGEST - end.toByteArray().size
    if (name.toByteArray().size <= most) return name + end
    val breaks = BreakIterator.getCharacterInstance().apply { setText(name) }
    var last = 0
    while (true) {
        val next = breaks.next()
        if (next == BreakIterator.DONE || name.substring(0, next).toByteArray().size > most) break
        last = next
    }
    return name.substring(0, last).trimEnd { it.isWhitespace() || it == '.' }.ifEmpty { "file" } + end
}

private fun typeOf(end: String) = if (end == "") null else MimeTypeMap.getSingleton().getMimeTypeFromExtension(end.lowercase())

/** What another app takes the file for. The name counts first, because the user sees it. */
internal fun typeOf(name: String, said: String?) = typeOf(name.substringAfterLast('.', "")) ?: said ?: "application/octet-stream"

private val PROPOSED = Regex("""filename\*?\s*=\s*(?:"([^"]*)"|([^;]*))""", RegexOption.IGNORE_CASE)

/** What the server says it is. Many say `application/octet-stream` for everything, and then the end of the name that they propose tells more. */
internal fun URLConnection.fileType(): String? {
    val said = plainType()
    if (said != null && said != "application/octet-stream") return said
    val names = PROPOSED.findAll(getHeaderField("Content-Disposition") ?: return said)
    return names.firstNotNullOfOrNull { typeOf((it.groupValues[1] + it.groupValues[2]).trim().substringAfterLast('.', "")) } ?: said
}

/** `text/html; charset=utf-8` without what comes after it. */
internal fun URLConnection.plainType() = getHeaderField("Content-Type")?.substringBefore(';')?.trim()?.lowercase()?.takeIf { Regex("[a-z0-9!#$&^_.+-]+/[a-z0-9!#$&^_.+-]+").matches(it) }
