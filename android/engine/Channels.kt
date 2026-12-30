package drip.engine

import android.os.Build
import android.util.AtomicFile
import java.io.File
import java.io.IOException
import java.util.Locale
import java.util.UUID

/**
 * For an app whose server has channels, as docs/server.md says: which one this phone asks for, its local group, and the number with which it
 * finds out itself whether it's in a share. All stay on the phone. Here and not in what a script saves, because a script that is broken must not
 * decide it alone: whatever is joined, a look also asks the [own] channel of the app build, and the newest release counts.
 */
internal class Channels(val own: String, folder: File) {
    init {
        require(isOwnName(own)) { "`$own` can't be the name of a channel" }
    }

    private val kept = AtomicFile(File(folder.path + ".channel"))
    private val keptGroup = AtomicFile(File(folder.path + ".group"))
    private val number = AtomicFile(File(folder.path + ".chance"))

    /** What the user joined in place of [own]. */
    @Volatile
    var joined: String? = kept.text()?.takeIf(::isJoinName)
        private set

    /** The local group of this phone (`Updates.set_group`). Never leaves the phone. */
    @Volatile
    var group: String? = keptGroup.text()?.takeIf(::isGroupName)
        private set

    /** The one that a look asks first. */
    val asks get() = joined ?: own

    /** Until [keep], only this start knows of it. */
    fun join(channel: String?) {
        joined = channel.takeIf { it != own }
    }

    /** Until [keep], only this start knows of it. */
    fun setGroup(name: String?) {
        group = name?.lowercase(Locale.ROOT)
    }

    /** Leaves an expired preview channel and removes it from disk if it was the persisted one. */
    fun leavePreview(expected: String) {
        if (joined != expected || !isPreview(expected)) return
        joined = null
        if (kept.text() == expected) kept.delete()
    }

    /** Makes the last [join] and [setGroup] last. */
    @Throws(IOException::class)
    fun keep() {
        val channel = joined
        if (channel != kept.text()?.takeIf(::isJoinName)) {
            if (channel == null) kept.delete() else kept.puts(channel)
        }
        val currentGroup = group
        if (currentGroup != keptGroup.text()?.takeIf(::isGroupName)) {
            if (currentGroup == null) keptGroup.delete() else keptGroup.puts(currentGroup)
        }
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

    /** For `updates.rs`: channels, chance, and the six local facts (cpu comes from the library itself). */
    fun lines(language: String = ""): String = listOf(
        own,
        joined ?: "",
        chance,
        androidMajor().toString(),
        clean(language),
        "",
        clean(Build.MANUFACTURER ?: ""),
        clean(Build.MODEL ?: ""),
        group ?: "",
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
        /** One-part name for a regular channel, preview slug, or local group (same rule as `is_slug` in Rust). */
        fun isSlug(name: String) = SLUG.matches(name)

        /** A preview channel `preview/<slug>`. */
        fun isPreview(name: String) = name.startsWith("preview/") && isSlug(name.removePrefix("preview/"))

        /** An app build's own channel: never a preview channel. */
        fun isOwnName(name: String) = isSlug(name)

        /** Any channel a phone can join (`Updates.join`): a regular channel or `preview/<slug>`, nothing else with `/`. */
        fun isJoinName(name: String) = isSlug(name) || isPreview(name)

        /** A local group name (`Updates.set_group`). */
        fun isGroupName(name: String) = isSlug(name)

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
