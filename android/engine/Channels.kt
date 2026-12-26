package drip.engine

import android.os.Build
import android.util.AtomicFile
import java.io.File
import java.io.IOException
import java.util.UUID

/**
 * For an app whose server has channels, as docs/server.md says: which one this phone asks for, and the number with which it finds out itself
 * whether it's in a share. Both stay on the phone. Here and not in what a script saves, because a script that is broken must not decide it alone:
 * whatever is joined, a look also asks the [own] channel of the app build, and the newest release counts.
 */
internal class Channels(val own: String, folder: File) {
    init {
        require(isName(own)) { "`$own` can't be the name of a channel" }
    }

    private val kept = AtomicFile(File(folder.path + ".channel"))
    private val number = AtomicFile(File(folder.path + ".chance"))

    /** What the user joined in place of [own]. */
    @Volatile
    var joined: String? = kept.text()?.takeIf(::isName)
        private set

    /** The one that a look asks first. */
    val asks get() = joined ?: own

    /** Until [keep], only this start knows of it. */
    fun join(channel: String?) {
        joined = channel.takeIf { it != own }
    }

    /** Makes the last [join] last. */
    @Throws(IOException::class)
    fun keep() {
        val channel = joined
        if (channel == kept.text()?.takeIf(::isName)) return
        if (channel == null) kept.delete() else kept.puts(channel)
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
    fun lines(language: String = ""): String = listOf(
        own,
        joined ?: "",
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
        /** As `is_channel` on the server. */
        fun isName(name: String) = NAME.matches(name)
        private val NAME = Regex("[a-z0-9][a-z0-9-]{0,29}")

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
