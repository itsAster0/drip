package drip.engine

import android.content.Context
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** The app around the engine. Everything here is called on the engine's thread. */
interface Phone {
    /** The two of `Renderer`. */
    fun present(changes: ByteBuffer)
    fun measure(questions: ByteBuffer): ByteBuffer

    /**
     * An effect of a plugin, such as `http.Http.get`. [Engine.answer] takes the results, on any thread and at any time. Until
     * then the script waits.
     */
    fun asked(call: Long, effect: String, inputs: List<Any?>)

    /** Nobody waits for the answer any more. */
    fun cancelled(call: Long)

    /** Something for the developer, such as `bug Range 12:34 7:5`, which `drip bug` explains. It holds no value of the app. */
    fun trouble(what: String)

    /** The engine is over, because the user left the last screen or after [Engine.close]. */
    fun ended()
}

/**
 * The engine in Rust, on a thread of its own. The other side of this border is `crates/drip-android/src/lib.rs`.
 *
 * What the app keeps is in three folders: [files] is in backups, [device] isn't, and the phone may clear [cache], also while
 * the app runs. Only one engine at a time has them open. The next one waits for that.
 */
class Engine(files: File, device: File, cache: File) {
    /** The folders that Android has for this. */
    constructor(context: Context) : this(context.filesDir, context.noBackupFilesDir, context.cacheDir)

    /** One folder for all, for tests. */
    constructor(folder: File) : this(folder, folder, folder)

    private val number = open()
    private val folders = listOf(files, device, cache).map { File(it, "saved").path.encodeToByteArray() }
    private val vault = Vault(File(files, "vault"))
    private lateinit var phone: Phone

    /**
     * Starts the thread, which runs a [module] that `drip build` made. A mistake in the engine or in [phone] is an exception
     * that ends the thread, and so the app.
     */
    fun start(module: ByteArray, phone: Phone) {
        // Laying out calls itself for each node inside another, up to 200 times.
        Thread(null, { work(module, phone); phone.ended() }, "engine", 1 shl 21).start()
    }

    /** What the thread does, until the engine ends. */
    internal fun work(module: ByteArray, phone: Phone) {
        this.phone = phone
        val (files, device, cache) = folders.map(::direct)
        run(number, direct(module), files, device, cache)
    }

    private fun direct(bytes: ByteArray) = ByteBuffer.allocateDirect(bytes.size).put(bytes)

    /** The bytes of an event of the renderer, from the start of a direct buffer. They may be used again when it returns. */
    fun deliver(event: ByteBuffer) = send(number, event, event.remaining())

    /** The results of an effect, which have to be of its types. A second answer does nothing, and a wrong one is a bug there. */
    fun answer(call: Long, results: List<Any?>) = tell(Bytes().byte(1).long(call).values(results))

    /** The app can be seen, for `on App.active`. */
    fun active() = tell(Bytes().byte(2))

    /** It can't be seen any more. Everything `saved` is written now, because Android may end the app without a word. */
    fun background() = tell(Bytes().byte(3))

    /** The network is back, so what failed is fetched again. */
    fun online() = tell(Bytes().byte(4))

    private fun tell(news: Bytes) = news.take().let { tell(number, it, it.remaining()) }

    /** Events that wait are lost. */
    fun close() = close(number)

    // Rust calls these. The bytes belong to Rust, so nobody may write to them.

    @Suppress("unused")
    private fun present(block: ByteBuffer) = phone.present(block.asReadOnlyBuffer())

    @Suppress("unused")
    private fun measure(questions: ByteBuffer): ByteBuffer = phone.measure(questions.asReadOnlyBuffer())

    @Suppress("unused")
    private fun said(block: ByteBuffer) {
        val bytes = block.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN)
        when (val kind = bytes.get().toInt()) {
            1 -> phone.asked(bytes.getLong(), bytes.text(), bytes.values())
            2 -> phone.cancelled(bytes.getLong())
            3 -> phone.trouble(bytes.text())
            else -> throw IllegalStateException("the engine said $kind")
        }
    }

    @Suppress("unused")
    private fun seal(value: ByteBuffer): ByteBuffer? = vault.seal(value.asReadOnlyBuffer())

    @Suppress("unused")
    private fun unseal(sealed: ByteBuffer): ByteBuffer? = vault.open(sealed.asReadOnlyBuffer())

    private external fun open(): Long
    private external fun run(engine: Long, module: ByteBuffer, files: ByteBuffer, device: ByteBuffer, cache: ByteBuffer)
    private external fun send(engine: Long, event: ByteBuffer, size: Int)
    private external fun tell(engine: Long, news: ByteBuffer, size: Int)
    private external fun close(engine: Long)

    private companion object {
        init {
            System.loadLibrary("drip")
        }
    }
}
