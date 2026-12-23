package drip.engine

import java.nio.ByteBuffer

/**
 * The engine in Rust, on a thread of its own. The other side of this border is `crates/drip-android/src/lib.rs`.
 *
 * [deliver] and [close] are for the main thread and return at once.
 */
class Engine {
    private val number = open()
    private lateinit var show: (ByteBuffer) -> Unit
    private lateinit var size: (ByteBuffer) -> ByteBuffer

    /**
     * Starts the thread. [present] and [measure] are called on it, as in `Renderer`. A mistake there or in the engine is an
     * exception that ends the thread, and so the app. [ended] is called when the app wants to close, and after [close].
     */
    fun start(present: (ByteBuffer) -> Unit, measure: (ByteBuffer) -> ByteBuffer, ended: () -> Unit) {
        connect(present, measure)
        // Laying out calls itself for each node inside another, up to 200 times.
        Thread(null, { work(); ended() }, "engine", 1 shl 20).start()
    }

    internal fun connect(present: (ByteBuffer) -> Unit, measure: (ByteBuffer) -> ByteBuffer) {
        show = present
        size = measure
    }

    /** What the thread does, until the engine ends. */
    internal fun work() = run(number)

    /** The bytes of an event, from the start of a direct buffer. They may be used again when it returns. */
    fun deliver(event: ByteBuffer) = send(number, event, event.remaining())

    /** Events that wait are lost. */
    fun close() = close(number)

    // Rust calls these two. The bytes belong to Rust, so nobody may write to them.

    @Suppress("unused")
    private fun present(block: ByteBuffer) = show(block.asReadOnlyBuffer())

    @Suppress("unused")
    private fun measure(questions: ByteBuffer): ByteBuffer = size(questions.asReadOnlyBuffer())

    private external fun open(): Long
    private external fun run(engine: Long)
    private external fun send(engine: Long, event: ByteBuffer, size: Int)
    private external fun close(engine: Long)

    private companion object {
        init {
            System.loadLibrary("drip")
        }
    }
}
