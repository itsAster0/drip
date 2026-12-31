package drip.engine

import android.os.Build
import android.util.AtomicFile
import java.io.File
import java.io.IOException
import java.util.UUID

/**
 * The saved pick and private server data live beside releases in the no-backup folder.
 * Only the phone uses the random number for selecting its share.
 */
internal class Channels(val own: String, folder: File) {
    init {
        require(isOwnName(own)) { "`$own` can't be the name of a channel" }
    }

    private val kept = AtomicFile(File(folder.path + ".channel"))
    private val number = AtomicFile(File(folder.path + ".chance"))

    // The whole choice changes atomically. Data can contain arbitrary line breaks.
    class Choice(val pick: String?, val data: String, val current: String, val allowed: List<String>)

    private fun readChoice(): Choice {
        val fields = kept.text()?.split('\n', limit = 4)
        if (fields == null || fields.size != 4) return Choice(null, "", own, emptyList())
        val pick = fields[0].takeIf(::isJoinName)
        val current = fields[1].takeIf(::isJoinName) ?: own
        val allowed = fields[2].split(' ').filter(::isJoinName)
        return Choice(pick, fields[3], current, allowed)
    }

    @Volatile
    var choice = readChoice()
        private set
    val joined get() = choice.pick
    val asks get() = choice.current

    private var proven = false

    @Synchronized
    fun change(next: Choice) {
        if (proven) write(next)
        choice = next
    }

    @Synchronized
    fun leavePreview(expected: String) {
        if (joined != expected || !isPreview(expected)) return
        val next = Choice(null, choice.data, own, choice.allowed)
        if (readChoice().pick == expected) write(next)
        choice = next
    }

    @Synchronized
    fun keep() {
        proven = true
        write(choice)
    }

    private fun write(next: Choice) {
        if (next.pick == null && next.current == own && next.allowed.isEmpty() && next.data.isEmpty()) {
            kept.delete()
            return
        }
        val text = listOf(next.pick.orEmpty(), next.current, next.allowed.joinToString(" "), next.data).joinToString("\n")
        if (kept.text() != text) kept.puts(text)
    }

    /** Made when it's first needed. One that can't be kept would be another at each start, and sooner or later in any share. So then there is none. */
    private val chance: String by lazy {
        number.text()?.takeIf { it.length == 36 && '\n' !in it } ?: UUID.randomUUID().toString().let {
            try {
                number.puts(it)
                it
            } catch (_: IOException) {
                ""
            }
        }
    }

    /** For `updates.rs`: channels, chance, and the five local facts (cpu comes from the library itself). */
    fun lines(language: String = "") = lines(null, facts(language))

    fun lines(route: Pair<String, String?>?, facts: String): String = listOf(
        route?.first ?: own,
        (if (route == null) joined else route.second) ?: "",
        facts,
    ).joinToString("\n")

    fun facts(language: String): String = listOf(
        chance,
        androidMajor().toString(),
        clean(language),
        "",
        clean(Build.MANUFACTURER ?: ""),
        clean(Build.MODEL ?: ""),
    ).joinToString("\n")

    private fun AtomicFile.text() = try {
        readFully().decodeToString()
    } catch (_: IOException) {
        null
    }

    private fun AtomicFile.puts(text: String) {
        baseFile.parentFile?.mkdirs()
        val out = startWrite()
        try {
            out.write(text.encodeToByteArray())
            finishWrite(out)
        } catch (error: IOException) {
            failWrite(out)
            throw error
        }
    }

    companion object {
        /** One-part name for a regular channel or preview slug (same rule as `is_slug` in Rust). */
        fun isSlug(name: String) = SLUG.matches(name)

        /** A preview channel `preview/<slug>`. */
        fun isPreview(name: String) = name.startsWith("preview/") && isSlug(name.removePrefix("preview/"))

        /** An app build's own channel: never a preview channel. */
        fun isOwnName(name: String) = isSlug(name)

        /** Any channel a phone can join (`Updates.join`): a regular channel or `preview/<slug>`, nothing else with `/`. */
        fun isJoinName(name: String) = isSlug(name) || isPreview(name)

        private val SLUG = Regex("[a-z0-9][a-z0-9-]{0,29}")

        /** Major Android version from `RELEASE`, falling back to `SDK_INT` on preview codenames. */
        internal fun androidMajor(release: String = Build.VERSION.RELEASE ?: "", sdk: Int = Build.VERSION.SDK_INT): Int {
            val lead = release.trim().takeWhile { it in '0'..'9' }
            lead.toIntOrNull()?.takeIf { it > 0 }?.let { return it }
            return when (sdk) {
                26, 27 -> 8
                28 -> 9
                29 -> 10
                30 -> 11
                31, 32 -> 12
                else -> (sdk - 20).coerceAtLeast(1)
            }
        }

        private fun clean(text: String) = text.map { if (it.isISOControl()) ' ' else it }.joinToString("").trim()
    }
}
