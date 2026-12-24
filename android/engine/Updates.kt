package drip.engine

import android.content.Context
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec

/** What an engine runs. A developer needs both to find the line of a bug: `drip bug release/sent/<number>-<madeFor>.lines ..` */
class Release(
    val number: Long,
    /** The short name of the app builds that it's for. */
    val madeFor: String,
    /** Nobody has seen its first screen yet. One that fails before that is tried once more, and then undone. */
    val isNew: Boolean,
)

/** Bytes that a server is asked for: those of [path] after the first [from], and never more than [most]. */
internal class Want(val path: String, val from: Long, val most: Long)

/**
 * The releases of the app, as docs/release.md says: the one that is inside it, and newer ones that come over the air into [folder].
 * [module], [list] and [second] are what `drip release` wrote for the app build. The other side is `crates/drip-android/src/updates.rs`.
 *
 * [server] is the address of the folder with the updates, which has to begin with `https://`. Without one, none ever come. [told] hears what
 * became of each look for one, for the developer.
 */
class Updates(
    folder: File,
    internal val module: ByteArray,
    private val list: ByteArray,
    private val second: ByteArray,
    server: String? = null,
    told: (String) -> Unit = {},
) {
    /** With what `drip release` left in `release/app`, which is in the folder [assets] of the app's assets. */
    constructor(context: Context, server: String? = null, assets: String = "release", told: (String) -> Unit = {}) : this(
        // Not in backups: another phone may have another build.
        File(context.noBackupFilesDir, "releases"),
        "$assets/files".let { files -> context.asset("$files/${context.assets.list(files)!!.single()}") },
        context.asset("$assets/release.list"),
        context.asset("$assets/second.der"),
        server,
        told,
    )

    private val path = folder.path.encodeToByteArray()
    private val place = ByteBuffer.allocateDirect(path.size).put(path)

    internal val server = server?.let { Server(this, it, folder, told) }

    /** What `run` gets besides the folders for `saved`. */
    internal fun parts() = listOf(path, list, second)

    /** What has to be asked for next. */
    private var want: Want? = null
    private var ready = false

    /**
     * Looks for an update, and says whether there is one now, for the next start of an engine. [get] asks the server and gives what comes to
     * its second input, as the place of the first byte and the bytes with their count. It says whether the server has such a file.
     */
    @Synchronized
    internal fun look(get: (Want, (Long, ByteArray, Int) -> Unit) -> Boolean): Boolean {
        val room = ByteBuffer.allocateDirect(ROOM)
        val look = look(place)
        while (true) {
            val want = this.want ?: return ready
            val there = get(want) { at, bytes, count ->
                for (from in 0 until count step ROOM) {
                    val size = minOf(ROOM, count - from)
                    room.clear()
                    room.put(bytes, from, size)
                    piece(place, look, at + from, room, size)
                }
            }
            // Only the list may be missing, when there is no update for this build.
            if (!there) return false
            came(place, look)
        }
    }

    // Rust calls these two.

    @Suppress("unused")
    private fun wants(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        val kind = bytes.get().toInt()
        ready = kind == 2
        want = if (kind == 1) {
            val (from, most) = bytes.getLong() to bytes.getLong()
            Want(bytes.text(), from, most)
        } else {
            null
        }
    }

    /** Whether the owner of a public key signed a list, by the phone's own ECDSA. Gets the key, the list and the signature. */
    @Suppress("unused")
    private fun verify(asked: ByteBuffer): ByteBuffer {
        val bytes = asked.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        val (key, list, signature) = List(3) { bytes.part() }
        val good = try {
            val public = KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(key))
            Signature.getInstance("SHA256withECDSA").run {
                initVerify(public)
                update(list)
                verify(signature)
            }
        } catch (_: Exception) {
            // Each phone has its own way to say that the bytes are damaged.
            false
        }
        return ByteBuffer.allocateDirect(1).put(if (good) 1 else 0)
    }

    private external fun look(place: ByteBuffer): Long
    private external fun piece(place: ByteBuffer, look: Long, at: Long, bytes: ByteBuffer, size: Int)
    private external fun came(place: ByteBuffer, look: Long)

    private companion object {
        const val ROOM = 1 shl 16

        fun Context.asset(name: String) = assets.open(name).use { it.readBytes() }

        init {
            System.loadLibrary("drip")
        }
    }
}
