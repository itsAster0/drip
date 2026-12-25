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
internal class Want(
    val path: String,
    val from: Long,
    val most: Long,
    val loaded: Long = 0,
    val total: Long = 0,
)

/** A release that is whole on the phone and waiting to start. [weight] is 0 Usual, 1 Important, 2 Urgent. */
internal data class ReadyUpdate(
    val number: Long,
    val weight: Int,
    val notes: Map<String, String>,
)

/** What the script hears about updates. */
internal sealed class UpdateState {
    object Nothing : UpdateState()
    data class Loading(val done: Double) : UpdateState()
    data class Ready(val update: ReadyUpdate) : UpdateState()
    /** [kind] matches `Error` in the language: 0 Offline, 1 TimedOut, 2 Denied, 3 Full, 4 Failed. */
    data class Failed(val kind: Int, val message: String) : UpdateState()
}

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

    private val jniLock = Any()

    /** What has to be asked for next. Only touched inside [jniLock]. */
    private var want: Want? = null
    private var readyUpdate: ReadyUpdate? = null

    /** Whether a release is whole on the phone and waiting to start. Never blocks on network I/O. */
    internal fun ready(): ReadyUpdate? = synchronized(jniLock) {
        try {
            came(place, 0)
            readyUpdate
        } catch (_: IllegalStateException) {
            null
        }
    }

    internal fun hasReady(): Boolean = ready() != null

    /**
     * Looks for an update, and says whether there is one now, for the next start of an engine.
     */
    internal fun look(get: (Want, (Long, ByteArray, Int) -> Unit) -> Boolean): Boolean = lookReady(get) != null

    /**
     * Looks for an update and gives the ready release if one is waiting (either just downloaded or already here).
     * [progress] hears the fraction downloaded (0.0 to 1.0) once files are needed.
     */
    internal fun lookReady(
        get: (Want, (Long, ByteArray, Int) -> Unit) -> Boolean,
        progress: (Double) -> Unit = {},
    ): ReadyUpdate? {
        val room = ByteBuffer.allocateDirect(ROOM)
        var current: Want?
        var doneReady: ReadyUpdate?
        val look = synchronized(jniLock) {
            val id = look(place)
            current = want
            doneReady = readyUpdate
            id
        }
        while (true) {
            val next = current ?: return doneReady
            if (next.total > 0) progress((next.loaded.toDouble() / next.total).coerceIn(0.0, 1.0))
            val base = next.loaded - next.from
            val there = get(next) { at, bytes, count ->
                for (from in 0 until count step ROOM) {
                    val size = minOf(ROOM, count - from)
                    synchronized(jniLock) {
                        room.clear()
                        room.put(bytes, from, size)
                        piece(place, look, at + from, room, size)
                    }
                }
                if (next.total > 0) progress(((base + at + count).toDouble() / next.total).coerceIn(0.0, 1.0))
            }
            // Only the list may be missing, when there is no update for this build; a waiting release stays ready.
            if (!there) return ready()
            synchronized(jniLock) {
                came(place, look)
                current = want
                doneReady = readyUpdate
            }
        }
    }

    // Rust calls these two.

    @Suppress("unused")
    private fun wants(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        when (bytes.get().toInt()) {
            1 -> {
                readyUpdate = null
                val from = bytes.getLong()
                val most = bytes.getLong()
                val loaded = bytes.getLong()
                val total = bytes.getLong()
                want = Want(bytes.text(), from, most, loaded, total)
            }
            2 -> {
                want = null
                val number = bytes.getLong()
                val weight = bytes.get().toInt() and 0xFF
                val count = bytes.getInt()
                val notes = buildMap(count) { repeat(count) { put(bytes.text(), bytes.text()) } }
                readyUpdate = ReadyUpdate(number, weight, notes)
            }
            else -> {
                want = null
                readyUpdate = null
            }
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
