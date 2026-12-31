package drip.engine

import android.content.Context
import android.os.Build
import android.os.Process
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.Locale

/** What an engine runs. A developer needs both to find the line of a bug: `drip bug release/sent/<number>-<madeFor>.lines ..` */
class Release(
    val number: Long,
    /** The short name of the app builds that it's for. */
    val madeFor: String,
    /** Nobody has seen its first screen yet. One that fails before that is tried once more, and then undone. */
    val isNew: Boolean,
    /** Release numbers that were tried and undone on this phone, sent by Rust with the release. */
    val undone: List<Long> = emptyList(),
)

/**
 * Bytes that a server is asked for: those of [path] after the first [from], and never more than [most]. [here] of [all] missing bytes have come.
 * After one that is [spare] another list comes, so any error of the server only means that it hasn't this one.
 */
internal class Want(
    val path: String,
    val from: Long,
    val most: Long,
    val here: Long = 0,
    val all: Long = 0,
    val spare: Boolean = false,
    val previewList: Boolean = false,
    val etag: String? = null,
)

/** Answer of one server request: `0 = Missing`, `1 = Body`, `2 = Unchanged` (304). */
internal data class Came(val status: Int, val etag: String = "") {
    companion object {
        const val MISSING = 0
        const val BODY = 1
        const val UNCHANGED = 2
    }
}

/** `Update` in the file of the language. */
internal sealed class UpdateState {
    object Nothing : UpdateState()
    data class Loading(val done: Double) : UpdateState()
    /** The newest release's [data]. */
    data class Ready(val weight: Int, val data: String) : UpdateState()
    /** The number of a case of `Error`. */
    data class Failed(val kind: Int, val message: String = "") : UpdateState()
}

/**
 * The releases of the app, as docs/release.md says: the one that is inside it, and newer ones that come over the air into [folder].
 * [module], [list] and [second] are what `drip release` wrote for the app build. The other side is `crates/drip-android/src/updates.rs`.
 *
 * [server] is the address of the folder with the updates, which has to begin with `https://`. Without one, none ever come. For a server that
 * runs `drip-server`, [channel] is the one that this app build asks for, such as `main`. [told] hears what became of each look for an update,
 * for the developer.
 */
class Updates(
    internal val folder: File,
    internal val module: ByteArray,
    private val list: ByteArray,
    private val second: ByteArray,
    server: String? = null,
    channel: String? = null,
    internal val delivery: Delivery = Delivery.WS,
    internal val appId: String? = null,
    told: (String) -> Unit = {},
) {
    enum class Delivery { WS, POLL }

    /** With what `drip release` left in `release/app`, which is in the folder [assets] of the app's assets. */
    constructor(
        context: Context,
        server: String? = null,
        channel: String? = null,
        assets: String = "release",
        delivery: Delivery = Delivery.WS,
        told: (String) -> Unit = {},
    ) : this(
        // Not in backups: another phone may have another build.
        File(context.noBackupFilesDir, "releases"),
        "$assets/files".let { files -> context.asset("$files/${context.assets.list(files)!!.single()}") },
        context.asset("$assets/release.list"),
        context.asset("$assets/second.der"),
        server,
        channel,
        delivery,
        context.packageName,
        told,
    ) {
        this.appContext = context.applicationContext ?: context
    }

    private var appContext: Context? = null

    /** Overridden only in tests to simulate other processes and exit reasons. */
    internal var pidOf: () -> Int = Process::myPid
    internal var clockOf: () -> Long = System::currentTimeMillis
    internal var exitOf: ((Int, Long) -> Int)? = null

    /** Set by `Engine` once `Phone.language` has chosen the app's language. */
    @Volatile
    internal var language: String? = null

    private val path = folder.path.encodeToByteArray()
    private val place = ByteBuffer.allocateDirect(path.size).put(path)

    internal val serverUrl: String? = server
    internal val channels = channel?.let { Channels(it, folder) }
    internal val server = server?.let { Server(this, it, folder, told) }

    /** What `run` gets besides the folders for `saved`. */
    internal fun parts() = listOf(path, list, second, startInfo())

    /** Reads `releases/run` before Rust locks the folder and resolves the previous process's exit reason on API 30+. */
    internal fun startInfo(): ByteArray {
        val pid = pidOf()
        val now = clockOf()
        val lastExit = previousExit(pid)
        return ByteBuffer.allocate(13).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(pid)
            .putLong(now)
            .put(lastExit.toByte())
            .array()
    }

    private fun previousExit(currentPid: Int): Int {
        val file = File(folder, "run")
        if (!file.isFile || file.length() != 52L) return 0
        val bytes = try {
            file.readBytes()
        } catch (_: Exception) {
            return 0
        }
        if (bytes.size != 52 || bytes[0] != 'D'.code.toByte() || bytes[1] != 'R'.code.toByte() ||
            bytes[2] != 'U'.code.toByte() || bytes[3] != 'N'.code.toByte() || bytes[4] != 2.toByte()
        ) return 0
        val view = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val oldPid = view.getInt(5)
        val oldStartedAt = view.getLong(9)
        if (oldPid <= 0 || oldPid == currentPid || oldStartedAt <= 0L) return 0
        exitOf?.let { return it(oldPid, oldStartedAt) }
        val context = appContext ?: return 0
        return if (Build.VERSION.SDK_INT >= 30) From30.exitReason(context, oldPid, oldStartedAt) else 0
    }

    /** What has to be asked for next, or else what waits for the next start. */
    private var want: Want? = null
    private var ready: UpdateState.Ready? = null

    /** What waits for the next start of an engine. */
    @Synchronized
    internal fun ready(): UpdateState.Ready? {
        came(place, 0, Came.BODY, EMPTY)
        return ready
    }

    internal fun facts() = channels?.facts(language ?: appContext?.let(Languages::current) ?: Locale.getDefault().toLanguageTag()).orEmpty()

    /**
     * Looks for an update, and gives the one that waits for the next start of an engine then. [get] asks the server and gives what comes to
     * its second input, as the place of the first byte and the bytes with their count. It returns whether the file was missing, came with a body,
     * or was unchanged (`304`). [loads] hears how much of all is here, from 0 to 1.
     */
    @Synchronized
    internal fun look(get: (Want, (Long, ByteArray, Int) -> Unit) -> Came, route: Pair<String, String?>? = null, facts: String = facts(), loads: (Double) -> Unit = {}): UpdateState.Ready? {
        val room = ByteBuffer.allocateDirect(ROOM)
        val lines = channels?.lines(route, facts).orEmpty().encodeToByteArray()
        val look = look(place, ByteBuffer.allocateDirect(lines.size).put(lines))
        while (true) {
            val next = want ?: return ready
            val before = next.here - next.from
            if (next.all > 0) loads(next.here.toDouble() / next.all)
            val answer = get(next) { at, bytes, count ->
                for (from in 0 until count step ROOM) {
                    val size = minOf(ROOM, count - from)
                    room.clear()
                    room.put(bytes, from, size)
                    piece(place, look, at + from, room, size)
                }
                if (next.all > 0) loads((before + at + count).toDouble() / next.all)
            }
            val tagBytes = answer.etag.encodeToByteArray()
            val tagBuffer = if (tagBytes.isEmpty()) EMPTY else ByteBuffer.allocateDirect(tagBytes.size).put(tagBytes)
            came(place, look, answer.status, tagBuffer)
        }
    }

    private var partsFromLook = emptyList<ByteArray>()

    @Suppress("unused")
    private fun lookParts(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        partsFromLook = buildList { while (bytes.hasRemaining()) add(bytes.part()) }
    }

    @Synchronized
    internal fun question(): List<String> {
        question(place)
        return partsFromLook.single().decodeToString().split('\n')
    }

    @Synchronized
    internal fun readLook(bytes: ByteArray): List<ByteArray> {
        envelope(ByteBuffer.allocateDirect(bytes.size).put(bytes))
        return partsFromLook.also { partsFromLook = emptyList() }
    }

    private external fun question(place: ByteBuffer)
    private external fun envelope(buffer: ByteBuffer)

    // Rust calls these two.

    @Suppress("unused")
    private fun wants(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        val kind = bytes.get().toInt()
        want = if (kind == 1) {
            val (from, most, here, all) = List(4) { bytes.getLong() }
            val spare = bytes.get().toInt() == 1
            val previewList = bytes.get().toInt() == 1
            val path = bytes.text()
            val etag = bytes.text().ifEmpty { null }
            Want(path, from, most, here, all, spare, previewList, etag)
        } else {
            null
        }
        ready = if (kind == 2) UpdateState.Ready(bytes.get().toInt(), bytes.text()) else null
    }

    /** Whether the owner of a public key signed a list, by the phone's own ECDSA. Gets the key, the list and the signature. */
    @Suppress("unused")
    private fun verify(asked: ByteBuffer): ByteBuffer {
        verifyCalls.incrementAndGet()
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

    private external fun look(place: ByteBuffer, channels: ByteBuffer): Long
    private external fun piece(place: ByteBuffer, look: Long, at: Long, bytes: ByteBuffer, size: Int)
    private external fun came(place: ByteBuffer, look: Long, status: Int, etag: ByteBuffer)

    internal companion object {
        const val ROOM = 1 shl 16
        val EMPTY: ByteBuffer = ByteBuffer.allocateDirect(0)
        /** How many times [verify] ran, for tests confirming `304` skips ECDSA verification. */
        val verifyCalls = java.util.concurrent.atomic.AtomicInteger()

        fun Context.asset(name: String) = assets.open(name).use { it.readBytes() }

        init {
            System.loadLibrary("drip")
        }
    }
}
