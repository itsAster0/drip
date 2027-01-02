package drip.test

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.app.Instrumentation.ActivityResult
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Rect
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import android.util.Log
import android.view.FrameMetrics
import android.view.View
import android.view.ViewGroup
import android.view.Window
import drip.plugin.App
import drip.plugin.Call
import drip.plugin.Kind as PluginKind
import drip.plugin.Kinds
import drip.plugin.Outlet
import drip.plugin.Tries
import java.io.File
import java.nio.charset.Charset
import java.util.Random
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin
import plugin.camera.BarcodeReader
import plugin.camera.BusyRetry
import plugin.camera.CameraAnswer
import plugin.camera.CameraFiles
import plugin.camera.CameraPreview
import plugin.camera.Code
import plugin.camera.CodeScanner
import plugin.camera.Facing
import plugin.camera.FrameSlot
import plugin.camera.Kind
import plugin.camera.Limits
import plugin.camera.PhotoKind
import plugin.camera.PhotoShelf
import plugin.camera.QrReader
import plugin.camera.QrReedSolomon
import plugin.camera.QrTables
import plugin.camera.Reading
import plugin.camera.State
import plugin.camera.Video
import plugin.camera.VideoLimits
import plugin.camera.VideoShelf
import plugin.camera.clampExposure
import plugin.camera.clampZoom
import plugin.camera.cropRegionForZoom
import plugin.camera.exposureBoundsOf
import plugin.camera.queryExposure
import plugin.camera.queryZoom
import plugin.camera.zoomBoundsOf

/** Mini test-only QR encoder (ISO/IEC 18004) to test versions 1..40, all EC levels and all 4 modes on-device. */
private object TestQrEncoder {
    private val exp = QrTables.EXP
    private val log = QrTables.LOG

    private fun mul(a: Int, b: Int): Int = if (a == 0 || b == 0) 0 else exp[log[a] + log[b]]

    private fun rsGenerator(deg: Int): IntArray {
        var poly = intArrayOf(1)
        for (i in 0 until deg) {
            val next = IntArray(poly.size + 1)
            val root = exp[i]
            for (j in poly.indices) {
                next[j] = next[j] xor poly[j]
                next[j + 1] = next[j + 1] xor mul(poly[j], root)
            }
            poly = next
        }
        return poly
    }

    private fun rsRemainder(data: IntArray, ecCount: Int): IntArray {
        val gen = rsGenerator(ecCount)
        val rem = IntArray(ecCount)
        for (b in data) {
            val factor = b xor rem[0]
            System.arraycopy(rem, 1, rem, 0, ecCount - 1)
            rem[ecCount - 1] = 0
            if (factor != 0) {
                for (j in 0 until ecCount) {
                    rem[j] = rem[j] xor mul(gen[j + 1], factor)
                }
            }
        }
        return rem
    }

    class BitBuf {
        private val bits = ArrayList<Int>(256)
        val size get() = bits.size
        fun put(value: Int, count: Int) {
            for (i in count - 1 downTo 0) bits.add((value ushr i) and 1)
        }
        fun toBytes(): IntArray {
            val out = IntArray(bits.size / 8)
            for (i in out.indices) {
                var v = 0
                for (b in 0 until 8) v = (v shl 1) or bits[i * 8 + b]
                out[i] = v
            }
            return out
        }
    }

    enum class Mode { NUMERIC, ALPHANUMERIC, BYTE_UTF8, BYTE_LATIN1, KANJI }

    /** Encodes arbitrary data bits into a dim x dim matrix, with optional codeword corruption. */
    fun encodeBits(
        version: Int,
        ecLevel: Int,
        mask: Int = 2,
        corruptCodewords: Int = 0,
        write: (BitBuf) -> Unit,
    ): Pair<ByteArray, Int> {
        val dim = 17 + 4 * version
        val totalCw = QrTables.totalCodewords(version)
        val ecPerBlock = QrTables.ecCodewordsPerBlock(version, ecLevel)
        val numBlocks = QrTables.blockCount(version, ecLevel)
        val dataCw = totalCw - ecPerBlock * numBlocks

        val buf = BitBuf()
        write(buf)
        val capBits = dataCw * 8
        check(buf.size <= capBits) { "Payload too large for v$version EC=$ecLevel" }
        buf.put(0, min(4, capBits - buf.size))
        while (buf.size % 8 != 0) buf.put(0, 1)
        var padIdx = 0
        while (buf.size < capBits) {
            buf.put(if ((padIdx++ and 1) == 0) 0xEC else 0x11, 8)
        }
        val dataBytes = buf.toBytes()

        val g2 = totalCw % numBlocks
        val g1 = numBlocks - g2
        val shortTotal = totalCw / numBlocks
        val shortData = shortTotal - ecPerBlock
        val dataBlocks = Array(numBlocks) { b -> IntArray(if (b < g1) shortData else shortData + 1) }
        val ecBlocks = Array(numBlocks) { IntArray(ecPerBlock) }
        var pos = 0
        for (b in 0 until numBlocks) {
            val d = dataBlocks[b]
            for (j in d.indices) d[j] = dataBytes[pos++]
            ecBlocks[b] = rsRemainder(d, ecPerBlock)
        }
        // Corrupt the requested number of codewords in block 0 (for testing exact RS error bounds).
        for (e in 0 until corruptCodewords) {
            if (e < dataBlocks[0].size) {
                dataBlocks[0][e] = dataBlocks[0][e] xor (0x55 + e)
            } else {
                val ecIdx = e - dataBlocks[0].size
                ecBlocks[0][ecIdx] = ecBlocks[0][ecIdx] xor (0x33 + ecIdx)
            }
        }
        val interleaved = IntArray(totalCw)
        var out = 0
        for (j in 0 until shortData) for (b in 0 until numBlocks) interleaved[out++] = dataBlocks[b][j]
        for (b in g1 until numBlocks) interleaved[out++] = dataBlocks[b][shortData]
        for (j in 0 until ecPerBlock) for (b in 0 until numBlocks) interleaved[out++] = ecBlocks[b][j]

        val grid = ByteArray(dim * dim)
        val fn = QrTables.functionMask(version)
        fun set(x: Int, y: Int, black: Boolean) {
            if (x in 0 until dim && y in 0 until dim) grid[y * dim + x] = if (black) 1 else 0
        }
        fun finder(x0: Int, y0: Int) {
            for (dy in -1..7) for (dx in -1..7) {
                val black = dx in 0..6 && dy in 0..6 && (
                    dx == 0 || dx == 6 || dy == 0 || dy == 6 || (dx in 2..4 && dy in 2..4)
                )
                set(x0 + dx, y0 + dy, black)
            }
        }
        finder(0, 0)
        finder(dim - 7, 0)
        finder(0, dim - 7)
        for (i in 8 until dim - 8) {
            set(i, 6, (i and 1) == 0)
            set(6, i, (i and 1) == 0)
        }
        set(8, dim - 8, true)
        val centers = QrTables.ALIGNMENT[version - 1]
        for (cy in centers) for (cx in centers) {
            if ((cx == 6 && cy == 6) || (cx == 6 && cy == dim - 7) || (cx == dim - 7 && cy == 6)) continue
            for (dy in -2..2) for (dx in -2..2) {
                set(cx + dx, cy + dy, max(abs(dx), abs(dy)) != 1)
            }
        }
        val fmt = QrTables.FORMAT_WORDS[(ecLevel shl 3) or mask]
        for (i in 0..5) set(i, 8, ((fmt ushr (14 - i)) and 1) != 0)
        set(7, 8, ((fmt ushr 8) and 1) != 0)
        set(8, 8, ((fmt ushr 7) and 1) != 0)
        set(8, 7, ((fmt ushr 6) and 1) != 0)
        for (i in 0..5) set(8, 5 - i, ((fmt ushr (5 - i)) and 1) != 0)
        for (i in 0..6) set(8, dim - 1 - i, ((fmt ushr (14 - i)) and 1) != 0)
        for (i in 0..7) set(dim - 8 + i, 8, ((fmt ushr (7 - i)) and 1) != 0)
        if (version >= 7) {
            val vw = QrTables.VERSION_WORDS[version - 7]
            for (i in 0 until 18) {
                val bit = ((vw ushr i) and 1) != 0
                val a = i / 3
                val b = dim - 11 + (i % 3)
                set(b, a, bit)
                set(a, b, bit)
            }
        }
        var bitIdx = 0
        val totalBits = totalCw * 8
        var up = true
        var col = dim - 1
        while (col > 0) {
            if (col == 6) col--
            for (step in 0 until dim) {
                val y = if (up) dim - 1 - step else step
                for (dx in 0..1) {
                    val x = col - dx
                    if (!fn[y * dim + x]) {
                        var bit = if (bitIdx < totalBits) (interleaved[bitIdx ushr 3] ushr (7 - (bitIdx and 7))) and 1 else 0
                        bitIdx++
                        if (QrTables.isMasked(mask, x, y)) bit = bit xor 1
                        grid[y * dim + x] = bit.toByte()
                    }
                }
            }
            up = !up
            col -= 2
        }
        return grid to dim
    }

    /** Encodes [text] into a dim x dim binary matrix (1 = dark, 0 = light). */
    fun encode(
        text: String,
        version: Int,
        ecLevel: Int,
        mode: Mode = Mode.BYTE_UTF8,
        mask: Int = 2,
        corruptCodewords: Int = 0,
    ): Pair<ByteArray, Int> {
        val tier = when { version <= 9 -> 0; version <= 26 -> 1; else -> 2 }
        return encodeBits(version, ecLevel, mask, corruptCodewords) { buf ->
            when (mode) {
                Mode.NUMERIC -> {
                    buf.put(1, 4)
                    buf.put(text.length, when (tier) { 0 -> 10; 1 -> 12; else -> 14 })
                    var i = 0
                    while (i + 3 <= text.length) {
                        buf.put(text.substring(i, i + 3).toInt(), 10)
                        i += 3
                    }
                    if (text.length - i == 2) buf.put(text.substring(i, i + 2).toInt(), 7)
                    else if (text.length - i == 1) buf.put(text[i] - '0', 4)
                }
                Mode.ALPHANUMERIC -> {
                    buf.put(2, 4)
                    buf.put(text.length, when (tier) { 0 -> 9; 1 -> 11; else -> 13 })
                    var i = 0
                    while (i + 2 <= text.length) {
                        val v = QrTables.ALPHANUMERIC.indexOf(text[i]) * 45 + QrTables.ALPHANUMERIC.indexOf(text[i + 1])
                        buf.put(v, 11)
                        i += 2
                    }
                    if (i < text.length) buf.put(QrTables.ALPHANUMERIC.indexOf(text[i]), 6)
                }
                Mode.BYTE_UTF8, Mode.BYTE_LATIN1 -> {
                    val raw = text.toByteArray(if (mode == Mode.BYTE_UTF8) Charsets.UTF_8 else Charsets.ISO_8859_1)
                    buf.put(4, 4)
                    buf.put(raw.size, if (tier == 0) 8 else 16)
                    for (b in raw) buf.put(b.toInt() and 0xFF, 8)
                }
                Mode.KANJI -> {
                    val sjis = text.toByteArray(Charset.forName("Shift_JIS"))
                    val count = sjis.size / 2
                    buf.put(8, 4)
                    buf.put(count, when (tier) { 0 -> 8; 1 -> 10; else -> 12 })
                    for (i in 0 until count) {
                        val code = ((sjis[i * 2].toInt() and 0xFF) shl 8) or (sjis[i * 2 + 1].toInt() and 0xFF)
                        val sub = if (code in 0x8140..0x9FFC) code - 0x8140 else code - 0xC140
                        val v = ((sub ushr 8) * 0xC0) + (sub and 0xFF)
                        buf.put(v, 13)
                    }
                }
            }
        }
    }

    fun encodeEci(text: String, eci: Int, charset: Charset, version: Int = 3, ecLevel: Int = QrTables.EC_M): Pair<ByteArray, Int> =
        encodeBits(version, ecLevel) { buf ->
            buf.put(7, 4) // ECI mode
            if (eci < 128) {
                buf.put(eci, 8)
            } else {
                buf.put(0x80 or ((eci ushr 8) and 0x3F), 8)
                buf.put(eci and 0xFF, 8)
            }
            val raw = text.toByteArray(charset)
            buf.put(4, 4) // Byte mode
            buf.put(raw.size, 8)
            for (b in raw) buf.put(b.toInt() and 0xFF, 8)
        }
}

/** Test-only 1D barcode image renderer for EAN-13, EAN-8, UPC-A, and Code 128. */
private object TestBarcodeEncoder {
    private val L = arrayOf("0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011", "0110111", "0001011")
    private val G = arrayOf("0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001", "0001001", "0010111")
    private val R = arrayOf("1110010", "1100110", "1101100", "1000010", "1011100", "1001110", "1010000", "1000100", "1001000", "1110100")
    private val PARITY = arrayOf("LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL")

    fun ean13Bits(digits13: String): String = buildString {
        append("0000000000")
        append("101")
        val p = PARITY[digits13[0] - '0']
        for (i in 0 until 6) {
            val d = digits13[i + 1] - '0'
            append(if (p[i] == 'L') L[d] else G[d])
        }
        append("01010")
        for (i in 7 until 13) append(R[digits13[i] - '0'])
        append("101")
        append("0000000000")
    }

    fun ean8Bits(digits8: String): String = buildString {
        append("0000000000")
        append("101")
        for (i in 0 until 4) append(L[digits8[i] - '0'])
        append("01010")
        for (i in 4 until 8) append(R[digits8[i] - '0'])
        append("101")
        append("0000000000")
    }

    fun code128Symbols(startCode: Int, dataSymbols: List<Int>): String {
        val codes = ArrayList<Int>(dataSymbols.size + 2)
        codes += startCode
        codes.addAll(dataSymbols)
        var sum = startCode
        for (i in 1 until codes.size) sum += codes[i] * i
        codes += sum % 103
        return buildString {
            append("0000000000")
            for (c in codes) {
                val pat = BarcodeReader.CODE128[c]
                for (i in pat.indices) {
                    val ch = if ((i and 1) == 0) '1' else '0'
                    repeat(pat[i]) { append(ch) }
                }
            }
            // Stop: 2,3,3,1,1,1,2
            append("1100011101011")
            append("0000000000")
        }
    }

    fun code128Bits(text: String, codeC: Boolean = false): String {
        val start = if (codeC) 105 else 104
        val data = ArrayList<Int>()
        if (codeC) {
            var i = 0
            while (i + 1 < text.length) {
                data += text.substring(i, i + 2).toInt()
                i += 2
            }
        } else {
            for (ch in text) data += (ch.code - 32)
        }
        return code128Symbols(start, data)
    }

    fun render(bits: String, scale: Int = 3, width: Int = 480, height: Int = 240, vertical: Boolean = false, flip: Boolean = false, gradient: Boolean = false): Triple<ByteArray, Int, Int> {
        val img = ByteArray(width * height) { 235.toByte() }
        val barLen = bits.length * scale
        val b = if (flip) bits.reversed() else bits
        if (!vertical) {
            val x0 = (width - barLen) / 2
            val y0 = height / 4
            val y1 = height * 3 / 4
            for (y in y0 until y1) {
                val row = y * width
                for (i in b.indices) {
                    if (b[i] == '1') {
                        for (s in 0 until scale) {
                            val x = x0 + i * scale + s
                            if (x in 0 until width) img[row + x] = 20.toByte()
                        }
                    }
                }
            }
        } else {
            val y0 = (height - barLen) / 2
            val x0 = width / 4
            val x1 = width * 3 / 4
            for (i in b.indices) {
                if (b[i] == '1') {
                    for (s in 0 until scale) {
                        val y = y0 + i * scale + s
                        if (y in 0 until height) {
                            val row = y * width
                            for (x in x0 until x1) img[row + x] = 20.toByte()
                        }
                    }
                }
            }
        }
        if (gradient) {
            for (y in 0 until height) {
                val row = y * width
                for (x in 0 until width) {
                    val shift = -60 + (120 * x) / width
                    val v = ((img[row + x].toInt() and 0xFF) + shift).coerceIn(10, 250)
                    img[row + x] = v.toByte()
                }
            }
        }
        return Triple(img, width, height)
    }
}

/** Renders a QR binary grid into a grayscale luma image with optional rotation, tilt, scale, blur, logo, lighting, inversion, and noise. */
private fun renderQrImage(
    grid: ByteArray,
    dim: Int,
    width: Int = 480,
    height: Int = 480,
    scale: Float = 8f,
    angleDeg: Float = 0f,
    tiltX: Float = 0f,
    tiltY: Float = 0f,
    inverted: Boolean = false,
    dark: Int = 20,
    light: Int = 235,
    gradientStrength: Float = 0f,
    blurPasses: Int = 0,
    logoFrac: Float = 0f,
    noiseStd: Float = 0f,
    rng: Random? = null,
): ByteArray {
    val bg = if (inverted) dark else light
    val img = ByteArray(width * height) { bg.toByte() }
    val cx = width / 2f
    val cy = height / 2f
    val halfQr = dim / 2f
    val rad = angleDeg * PI / 180.0
    val ca = cos(rad).toFloat()
    val sa = sin(rad).toFloat()
    val logoHalf = dim * logoFrac * 0.5f

    for (y in 0 until height) {
        val dy = y - cy
        val row = y * width
        for (x in 0 until width) {
            val dx = x - cx
            // Inverse perspective projection from image plane to rotated QR coordinates.
            val denom = 1f + tiltX * (dx / width) + tiltY * (dy / height)
            if (denom <= 0.2f) continue
            val ux = dx / denom
            val uy = dy / denom
            val rx = (ux * ca + uy * sa) / scale + halfQr
            val ry = (-ux * sa + uy * ca) / scale + halfQr
            val mx = kotlin.math.floor(rx.toDouble()).toInt()
            val my = kotlin.math.floor(ry.toDouble()).toInt()
            var isDark = if (mx in 0 until dim && my in 0 until dim) {
                if (logoHalf > 0f && abs(rx - halfQr) < logoHalf && abs(ry - halfQr) < logoHalf) {
                    false // Center logo white patch
                } else {
                    grid[my * dim + mx].toInt() != 0
                }
            } else {
                false
            }
            if (inverted) isDark = !isDark
            var v = if (isDark) dark.toFloat() else light.toFloat()
            if (gradientStrength != 0f) {
                val gx = (x.toFloat() / width - 0.5f) * gradientStrength
                val gy = (y.toFloat() / height - 0.5f) * gradientStrength * 0.6f
                v += gx + gy
            }
            if (noiseStd > 0f && rng != null) {
                v += (rng.nextGaussian() * noiseStd).toFloat()
            }
            img[row + x] = v.roundToInt().coerceIn(0, 255).toByte()
        }
    }
    var cur = img
    repeat(blurPasses) {
        val next = ByteArray(width * height)
        for (y in 0 until height) {
            val y0 = max(0, y - 1)
            val y1 = min(height - 1, y + 1)
            val row = y * width
            for (x in 0 until width) {
                val x0 = max(0, x - 1)
                val x1 = min(width - 1, x + 1)
                var s = 0
                for (yy in y0..y1) {
                    val r = yy * width
                    for (xx in x0..x1) s += cur[r + xx].toInt() and 0xFF
                }
                next[row + x] = (s / ((y1 - y0 + 1) * (x1 - x0 + 1))).toByte()
            }
        }
        cur = next
    }
    return cur
}

private class CamScript(context: Context) {
    val answers = LinkedBlockingQueue<String>()
    val app = App(context).apply {
        outlet = object : Outlet {
            override fun answer(call: Long, results: List<Any?>) {
                answers += results.joinToString(",")
            }
            override fun happened(event: String, inputs: List<Any?>) = Unit
            override fun trouble(why: String) = Unit
        }
    }
    private val next = AtomicInteger(1)

    fun <T> askTries(kind: PluginKind<T>, call: (Tries<T>) -> Unit): String {
        val n = next.getAndIncrement().toLong()
        app.begins(n)
        call(Tries(n, app, "Camera.test", false, kind))
        return answers.poll(10, TimeUnit.SECONDS) ?: error("no answer from Camera")
    }

    fun <T> askCall(kind: PluginKind<T>, call: (Call<T>) -> Unit): String {
        val n = next.getAndIncrement().toLong()
        app.begins(n)
        call(Call(n, app, "Camera.test", false, kind))
        return answers.poll(10, TimeUnit.SECONDS) ?: error("no answer from Camera")
    }
}

private fun findCameraPreview(root: View): CameraPreview? {
    // CameraPreview's FrameLayout is the first child inside PhonePart.
    if (root is ViewGroup) {
        for (i in 0 until root.childCount) {
            val child = root.getChildAt(i)
            val tag = child.javaClass.enclosingClass
            if (tag == CameraPreview::class.java) {
                // Find the enclosing CameraPreview via synthetic outer reference field.
                val f = child.javaClass.declaredFields.firstOrNull { it.type == CameraPreview::class.java }
                if (f != null) {
                    f.isAccessible = true
                    return f.get(child) as? CameraPreview
                }
            }
            findCameraPreview(child)?.let { return it }
        }
    }
    return null
}

// As the settings have them.
private val photos = Limits(bytes = 20L shl 20, reserve = 2L shl 20, cache = 200L shl 20, parallel = 3)
private val reading = Reading(
    interval = 67, cooldown = 2000, confirm = 1000, remember = 32, retries = 3, retry = 1000,
    frame_width = 1280, frame_height = 720, max_width = 1920, max_height = 1080,
)
private val videoLimits = VideoLimits(
    duration = 60_000L,
    bytes = 100L shl 20,
    cache = 200L shl 20,
    reserve = 2L shl 20,
)

private fun CameraPreview.showForTest(
    facing: Facing = Facing.Back,
    torch: Boolean = false,
    zoom: Double = 1.0,
    exposure: Long = 0L,
    paused: Boolean = false,
    kinds: List<Kind> = listOf(Kind.Qr),
    read: Reading = reading,
    recording: Boolean = false,
    audio: Boolean = false,
    limits: VideoLimits = videoLimits,
    onState: (State) -> Unit = {},
    onCode: (Code) -> Unit = {},
    onVideo: (Video?) -> Unit = {},
) = show(facing, torch, zoom, exposure, paused, kinds, read, recording, audio, limits, onState, onCode, onVideo)

val cameraTests: List<Pair<String, World.() -> Unit>> = listOf(
    "camera_reader: QR v1-40, all EC & modes, distortions, 1D barcodes, dedup and random-byte fuzz" to {
        val reader = QrReader()

        // 1. All 40 versions (v1..40) and all 4 EC levels (L/M/Q/H).
        val ecs = intArrayOf(QrTables.EC_L, QrTables.EC_M, QrTables.EC_Q, QrTables.EC_H)
        for (v in 1..40) {
            val ec = ecs[v % 4]
            val payload = "VER-$v-EC-$ec-OK"
            val (grid, dim) = TestQrEncoder.encode(payload, v, ec, TestQrEncoder.Mode.BYTE_UTF8, mask = v % 8)
            same(payload, reader.decodeGrid(grid, dim), "v$v EC=$ec direct grid")
        }
        // Full image decode on small, medium, and large versions (v1, v5, v15, v25, v40).
        for ((v, scale, size) in listOf(Triple(1, 8f, 260), Triple(5, 6f, 320), Triple(15, 4f, 400), Triple(25, 3f, 440), Triple(40, 2.5f, 520))) {
            val payload = "FULL-IMAGE-V$v"
            val (grid, dim) = TestQrEncoder.encode(payload, v, QrTables.EC_M)
            val img = renderQrImage(grid, dim, width = size, height = size, scale = scale)
            same(payload, reader.decode(img, size, size), "full image v$v")
        }

        // 2. All 4 encoding modes: Numeric, Alphanumeric, Byte (UTF-8 & Latin-1), Kanji.
        run {
            val num = "01234567890123456789"
            val (g1, d1) = TestQrEncoder.encode(num, 2, QrTables.EC_M, TestQrEncoder.Mode.NUMERIC)
            same(num, reader.decode(renderQrImage(g1, d1, 300, 300, 7f), 300, 300), "numeric")

            val alpha = "HTTPS://IN.EXAMPLE/ITEM-42"
            val (g2, d2) = TestQrEncoder.encode(alpha, 3, QrTables.EC_Q, TestQrEncoder.Mode.ALPHANUMERIC)
            same(alpha, reader.decode(renderQrImage(g2, d2, 320, 320, 7f), 320, 320), "alphanumeric")

            val utf8 = "Café नमस्ते 🚀"
            val (g3, d3) = TestQrEncoder.encode(utf8, 4, QrTables.EC_H, TestQrEncoder.Mode.BYTE_UTF8)
            same(utf8, reader.decode(renderQrImage(g3, d3, 340, 340, 7f), 340, 340), "utf8")

            val latin1 = "Crème brûlée 100%"
            val (g4, d4) = TestQrEncoder.encode(latin1, 3, QrTables.EC_M, TestQrEncoder.Mode.BYTE_LATIN1)
            same(latin1, reader.decode(renderQrImage(g4, d4, 320, 320, 7f), 320, 320), "latin1")

            val kanji = "日本語テスト"
            val (g5, d5) = TestQrEncoder.encode(kanji, 2, QrTables.EC_M, TestQrEncoder.Mode.KANJI)
            same(kanji, reader.decode(renderQrImage(g5, d5, 300, 300, 7f), 300, 300), "kanji")
        }

        // 3. Hard single-condition cases: rotated (0..315°), tilted, far, bad light, inverted, blurred, center logo.
        run {
            val msg = "https://tickets.example/pass/84920"
            val (gH, dH) = TestQrEncoder.encode(msg, 4, QrTables.EC_H)
            for (angle in listOf(0f, 35f, 90f, 140f, 180f, 225f, 270f, 315f)) {
                val img = renderQrImage(gH, dH, 420, 420, 6.5f, angleDeg = angle)
                same(msg, reader.decode(img, 420, 420), "angle $angle")
            }
            // Perspective tilt
            val tilted = renderQrImage(gH, dH, 480, 480, 7f, tiltX = 0.28f, tiltY = -0.22f)
            same(msg, reader.decode(tilted, 480, 480), "tilted")
            // Far away (small: 2.2 px/module inside 640x480)
            val far = renderQrImage(gH, dH, 640, 480, 2.2f)
            same(msg, reader.decode(far, 640, 480), "far away")
            // Bad light (dark + strong shadow gradient)
            val dark = renderQrImage(gH, dH, 420, 420, 6.5f, dark = 25, light = 95, gradientStrength = 70f)
            same(msg, reader.decode(dark, 420, 420), "bad light")
            // White on black (inverted)
            val inv = renderQrImage(gH, dH, 420, 420, 6.5f, inverted = true)
            same(msg, reader.decode(inv, 420, 420), "inverted white on black")
            // Mildly blurred
            val blurred = renderQrImage(gH, dH, 420, 420, 7f, blurPasses = 2)
            same(msg, reader.decode(blurred, 420, 420), "blurred")
            // Logo in the middle (covering 16% width/height = ~2.5% area, well within H's 30% EC)
            val logo = renderQrImage(gH, dH, 420, 420, 7f, logoFrac = 0.20f)
            same(msg, reader.decode(logo, 420, 420), "logo in middle")
        }

        // 4. Seeded distortion corpus: 100 random perspective + rotation + lighting + noise + blur pictures.
        run {
            val rng = Random(0x5EED_CAFE_1234L)
            var ok = 0
            var wrong = 0
            val total = 100
            for (i in 0 until total) {
                val payload = "SEED-ITEM-$i-${rng.nextInt(100000)}"
                val ver = 3 + (i % 6)
                val ec = if (i % 3 == 0) QrTables.EC_H else QrTables.EC_Q
                val (grid, dim) = TestQrEncoder.encode(payload, ver, ec, mask = i % 8)
                val img = renderQrImage(
                    grid, dim,
                    width = 480, height = 480,
                    scale = 3.5f + rng.nextFloat() * 2.5f,
                    angleDeg = rng.nextFloat() * 360f,
                    tiltX = (rng.nextFloat() - 0.5f) * 0.45f,
                    tiltY = (rng.nextFloat() - 0.5f) * 0.45f,
                    inverted = i % 10 == 0,
                    dark = 15 + rng.nextInt(45),
                    light = 160 + rng.nextInt(85),
                    gradientStrength = (rng.nextFloat() - 0.5f) * 90f,
                    blurPasses = if (i % 4 == 0) 1 else 0,
                    logoFrac = if (i % 5 == 0 && ec == QrTables.EC_H) 0.16f else 0f,
                    noiseStd = 4f + rng.nextFloat() * 12f,
                    rng = rng,
                )
                val decoded = reader.decode(img, 480, 480)
                if (decoded == payload) ok++
                else if (decoded != null) wrong++
            }
            Log.i("drip-camera", "seeded QR corpus: $ok/$total read, $wrong wrong")
            same(0, wrong, "QR must never return a wrong text")
            check(ok >= 85) { "expected >= 85/100 seeded distorted QR codes read, got $ok" }
        }

        // 5. Strict RS rejection + ISO/IEC 18004 Table 9 smaller-version error-correction caps.
        run {
            val (grid, dim) = TestQrEncoder.encode("STRICT-EC-CHECK", 2, QrTables.EC_L)
            val corrupt = grid.copyOf()
            for (y in 9 until dim - 1) for (x in 9 until dim - 1) {
                if ((x + y) % 2 == 0) corrupt[y * dim + x] = (corrupt[y * dim + x].toInt() xor 1).toByte()
            }
            val res = reader.decodeGrid(corrupt, dim)
            check(res == null || res == "STRICT-EC-CHECK") { "corrupted QR returned wrong text: $res" }

            // ISO/IEC 18004 Table 9: 1-L(2), 1-M(4), 1-Q(6), 1-H(8), 2-L(4), 3-L(7).
            val smallCaps = listOf(
                Triple(1, QrTables.EC_L, 2),
                Triple(1, QrTables.EC_M, 4),
                Triple(1, QrTables.EC_Q, 6),
                Triple(1, QrTables.EC_H, 8),
                Triple(2, QrTables.EC_L, 4),
                Triple(3, QrTables.EC_L, 7),
            )
            for ((ver, ec, maxErr) in smallCaps) {
                same(maxErr, QrTables.maxCorrectableErrors(ver, ec), "ISO Table 9 cap v$ver ec=$ec")
                val payload = "V$ver-$ec"
                val (okGrid, d) = TestQrEncoder.encode(payload, ver, ec, corruptCodewords = maxErr)
                same(payload, reader.decodeGrid(okGrid, d), "v$ver ec=$ec at exact cap $maxErr")
                val (overGrid, d2) = TestQrEncoder.encode(payload, ver, ec, corruptCodewords = maxErr + 1)
                same(null, reader.decodeGrid(overGrid, d2), "v$ver ec=$ec over cap ${maxErr + 1} rejected")
            }
            // Also verify direct QrReedSolomon.decode rejects > maxErrors even when <= ecCount / 2.
            val dummy = IntArray(26) { 0 }
            dummy[0] = 1; dummy[1] = 2; dummy[2] = 3 // 3 errors in 1-L (ecCount=7, maxErrors=2)
            same(false, QrReedSolomon.decode(dummy, ecCount = 7, maxErrors = 2), "RS rejects 3 errors for 1-L")
        }

        // 5b. Empty text, Structured Append, unknown ECI, and Java-supported ECI charsets.
        run {
            // Empty QR (terminator only) -> null.
            val (emptyGrid, emptyDim) = TestQrEncoder.encodeBits(1, QrTables.EC_M) { /* empty */ }
            same(null, reader.decodeGrid(emptyGrid, emptyDim), "empty QR returns null")

            // Structured Append (mode 3 + 16-bit header + payload) -> null.
            val (saGrid, saDim) = TestQrEncoder.encodeBits(2, QrTables.EC_M) { buf ->
                buf.put(3, 4)
                buf.put(0x0123, 16)
                buf.put(4, 4)
                val b = "PART1".toByteArray()
                buf.put(b.size, 8)
                for (c in b) buf.put(c.toInt() and 0xFF, 8)
            }
            same(null, reader.decodeGrid(saGrid, saDim), "Structured Append returns null")

            // Unknown ECI (999) -> null.
            val (unkEciGrid, unkEciDim) = TestQrEncoder.encodeEci("HELLO", 999, Charsets.UTF_8)
            same(null, reader.decodeGrid(unkEciGrid, unkEciDim), "unknown ECI returns null")

            // Known Java ECI charsets.
            val eciCases = listOf(
                Triple(4, "ISO-8859-2", "Zażółć"),
                Triple(17, "ISO-8859-15", "€10"),
                Triple(21, "windows-1250", "Český"),
                Triple(22, "windows-1251", "Привет"),
                Triple(23, "windows-1252", "€ café"),
                Triple(24, "windows-1256", "مرحبا"),
                Triple(25, "UTF-16BE", "Hi世界"),
                Triple(28, "Big5", "繁體"),
                Triple(29, "GB18030", "简体"),
                Triple(30, "EUC-KR", "한국"),
            )
            for ((eci, name, text) in eciCases) {
                val cs = runCatching { Charset.forName(name) }.getOrNull() ?: continue
                val (eg, ed) = TestQrEncoder.encodeEci(text, eci, cs, version = 3, ecLevel = QrTables.EC_M)
                same(text, reader.decodeGrid(eg, ed), "ECI $eci ($name)")
            }
        }

        // 6. 1D barcodes: EAN-13, EAN-8, UPC-A, Code 128 (B & C), rotated, flipped, bad light, bad checksum, FNC4.
        run {
            val bc = BarcodeReader()
            val allKinds = setOf(Kind.Ean13, Kind.Ean8, Kind.UpcA, Kind.Code128)

            val (ean13Img, ew, eh) = TestBarcodeEncoder.render(TestBarcodeEncoder.ean13Bits("4006381333931"), gradient = true)
            same(Code(Kind.Ean13, "4006381333931"), bc.decode(ean13Img, ew, eh, allKinds), "EAN-13")

            val (ean13Flip, fw, fh) = TestBarcodeEncoder.render(TestBarcodeEncoder.ean13Bits("4006381333931"), flip = true)
            same(Code(Kind.Ean13, "4006381333931"), bc.decode(ean13Flip, fw, fh, allKinds), "EAN-13 upside down")

            val (upcImg, uw, uh) = TestBarcodeEncoder.render(TestBarcodeEncoder.ean13Bits("0012345678905"))
            same(Code(Kind.UpcA, "012345678905"), bc.decode(upcImg, uw, uh, allKinds), "UPC-A")

            val (ean8Img, e8w, e8h) = TestBarcodeEncoder.render(TestBarcodeEncoder.ean8Bits("96385074"))
            same(Code(Kind.Ean8, "96385074"), bc.decode(ean8Img, e8w, e8h, allKinds), "EAN-8")

            val (c128B, bw, bh) = TestBarcodeEncoder.render(TestBarcodeEncoder.code128Bits("PKG-2026-A9"), scale = 2, width = 520, height = 220)
            same(Code(Kind.Code128, "PKG-2026-A9"), bc.decode(c128B, bw, bh, allKinds), "Code128-B")

            val (c128C, cw, ch) = TestBarcodeEncoder.render(TestBarcodeEncoder.code128Bits("9876543210", codeC = true), scale = 3, width = 480, height = 220, vertical = false, gradient = true)
            same(Code(Kind.Code128, "9876543210"), bc.decode(c128C, cw, ch, allKinds), "Code128-C")

            val (c128V, vw, vh) = TestBarcodeEncoder.render(TestBarcodeEncoder.code128Bits("BOX-77"), scale = 2, width = 240, height = 480, vertical = true)
            same(Code(Kind.Code128, "BOX-77"), bc.decode(c128V, vw, vh, allKinds), "Code128 vertical")

            // Bad check digit must return null.
            val (badEan, badW, badH) = TestBarcodeEncoder.render(TestBarcodeEncoder.ean13Bits("4006381333932"))
            same(null, bc.decode(badEan, badW, badH, allKinds), "bad EAN-13 check digit")

            // Code 128 FNC4 (100 in Set B, 101 in Set A) must return null rather than wrong text.
            val (fnc4B, fbW, fbH) = TestBarcodeEncoder.render(
                TestBarcodeEncoder.code128Symbols(104, listOf('A'.code - 32, 100, 'i'.code - 32)),
                scale = 3, width = 480, height = 220,
            )
            same(null, bc.decode(fnc4B, fbW, fbH, allKinds), "Code128-B FNC4 rejected")
            val (fnc4A, faW, faH) = TestBarcodeEncoder.render(
                TestBarcodeEncoder.code128Symbols(103, listOf('A'.code - 32, 101, 'B'.code - 32)),
                scale = 3, width = 480, height = 220,
            )
            same(null, bc.decode(fnc4A, faW, faH, allKinds), "Code128-A FNC4 rejected")
        }

        // 7. Random bytes fuzzing: never crashes, never returns a text, stays fast.
        run {
            val scanner = CodeScanner(2000, 1000, 32)
            val allKinds = setOf(Kind.Qr, Kind.Ean13, Kind.Ean8, Kind.UpcA, Kind.Code128)
            val rng = Random(42L)
            val buf = ByteArray(640 * 480)
            var maxMs = 0L
            var totalMs = 0L
            for (round in 0 until 60) {
                rng.nextBytes(buf)
                val t0 = System.nanoTime()
                val res = scanner.decodeRaw(buf, 640, 480, allKinds)
                val ms = (System.nanoTime() - t0) / 1_000_000L
                totalMs += ms
                if (ms > maxMs) maxMs = ms
                same(null, res, "random bytes round $round")
            }
            val avgMs = totalMs / 60.0
            Log.i("drip-camera", "random-byte fuzz 60x 640x480: avg=${"%.1f".format(avgMs)}ms, max=${maxMs}ms, 0 false reads")
            check(avgMs < 200.0 && maxMs < 600L) { "random bytes took too long: avg=${avgMs}ms max=${maxMs}ms" }
        }

        // 8. Multi-code deduplication (A, B, A, B), 1D 2-frame consensus within 1s, thread-safe reset, and 3-buffer pool.
        run {
            val scanner = CodeScanner(cooldownMs = 2000L, confirm1dWindowMs = 1000L, maxRemembered = 32)
            val a = Code(Kind.Qr, "A")
            val b = Code(Kind.Qr, "B")
            val fast = CodeScanner(50, 1000, 32)
            same(a, fast.filter(a, 1000L))
            same(a, fast.filter(a, 1050L))
            same(a, scanner.filter(a, 1000L), "emit A")
            same(null, scanner.filter(a, 1050L), "suppress A")
            // Two codes alternating A, B, A, B stay suppressed until each is out of sight for 2s.
            same(b, scanner.filter(b, 1100L), "emit B")
            same(null, scanner.filter(a, 1150L), "suppress A after B")
            same(null, scanner.filter(b, 1200L), "suppress B after A")
            same(null, scanner.filter(a, 2500L), "A refreshed at 1150 -> still in cooldown at 2500")
            same(null, scanner.filter(b, 2600L), "B refreshed at 1200 -> still in cooldown at 2600")
            same(a, scanner.filter(a, 4600L), "A out of sight >= 2s -> re-emitted")
            same(b, scanner.filter(b, 4700L), "B out of sight >= 2s -> re-emitted")
            scanner.reset()
            same(b, scanner.filter(b, 4730L), "reset clears cooldown")

            // 1D barcodes need 2 separate frames within 1 second agreeing.
            val ean = Code(Kind.Ean13, "4006381333931")
            val ean2 = Code(Kind.Ean13, "4006381333948")
            same(null, scanner.filter(ean, 10_000L), "1D first frame held back")
            same(null, scanner.filter(ean, 11_001L), "1D > 1s later still held back")
            same(ean, scanner.filter(ean, 11_400L), "1D 2nd frame within 1s emitted")
            same(null, scanner.filter(ean, 11_500L), "1D cooldown suppresses 3rd frame")
            // Different 1D codes alternating never falsely confirm each other.
            same(null, scanner.filter(ean2, 12_000L), "other 1D 1st frame")
            same(null, scanner.filter(Code(Kind.Code128, "XYZ"), 12_100L), "different 1D resets pending")
            same(Code(Kind.Code128, "XYZ"), scanner.filter(Code(Kind.Code128, "XYZ"), 12_200L), "matching 2nd frame emits")

            // Concurrent scan() + reset() thread safety.
            val (g, d) = TestQrEncoder.encode("THREAD-SAFE", 2, QrTables.EC_M)
            val img = renderQrImage(g, d, 240, 240, 6f)
            val err = AtomicReference<Throwable?>(null)
            val stop = AtomicBoolean(false)
            val resetter = Thread {
                try {
                    while (!stop.get()) scanner.reset()
                } catch (t: Throwable) {
                    err.set(t)
                }
            }
            resetter.start()
            try {
                repeat(40) { i ->
                    scanner.scan(img, 240, 240, setOf(Kind.Qr), 20_000L + i * 10L)
                }
            } finally {
                stop.set(true)
                resetter.join(2_000L)
            }
            same(null, err.get(), "concurrent reset() + scan() must not fail")

            // 3-buffer pool: buffer held by worker is never overwritten by rapid incoming frames.
            val slot = FrameSlot()
            slot.start()
            val b0 = slot.acquireWriteBuffer(64)
            b0.fill(0x11)
            slot.publish(b0, 8, 8)
            val held = slot.takeForDecode()!!
            for (round in 1..12) {
                val wb = slot.acquireWriteBuffer(64)
                wb.fill((0x20 + round).toByte())
                slot.publish(wb, 8, 8)
            }
            check(held.data.all { it == 0x11.toByte() }) { "in-use worker buffer was overwritten!" }
            slot.releaseAfterDecode(held.data)
            slot.stop()
        }

        // 9. Benchmark 640x480 vs 1280x720 on emulator: smallest readable QR + ms/frame.
        run {
            val payload = "https://tickets.example/pass/84920"
            val (qGrid, qDim) = TestQrEncoder.encode(payload, 3, QrTables.EC_M)
            val allKinds = setOf(Kind.Qr, Kind.Ean13, Kind.Ean8, Kind.UpcA, Kind.Code128)
            val benchScanner = CodeScanner(2000, 1000, 32)
            for ((w, h) in listOf(640 to 480, 1280 to 720)) {
                // Find smallest QR as fraction of frame height (same physical size at both resolutions),
                // both sharp and with 1-pass lens blur.
                val fracs = listOf(0.50f, 0.35f, 0.25f, 0.18f, 0.14f, 0.11f, 0.09f, 0.08f, 0.07f, 0.065f, 0.06f, 0.055f, 0.05f, 0.045f, 0.04f, 0.035f, 0.03f, 0.025f)
                var sharpFrac = 1.0f
                var sharpPx = 0
                var blurFrac = 1.0f
                var blurPx = 0
                for (frac in fracs) {
                    val qrPx = h * frac
                    val scale = qrPx / qDim
                    val img = renderQrImage(qGrid, qDim, w, h, scale = scale)
                    if (reader.decode(img, w, h) == payload) {
                        sharpFrac = frac
                        sharpPx = qrPx.roundToInt()
                    }
                    val bImg = renderQrImage(qGrid, qDim, w, h, scale = scale, blurPasses = 1)
                    if (reader.decode(bImg, w, h) == payload) {
                        blurFrac = frac
                        blurPx = qrPx.roundToInt()
                    }
                }
                // Measure average ms/frame across 10 QR frames and 10 empty gradient frames (typical live preview).
                val qrImg = renderQrImage(qGrid, qDim, w, h, scale = (h * 0.25f) / qDim)
                val emptyImg = ByteArray(w * h) { idx -> ((idx % w) * 180 / w + 30).toByte() }
                // Warm up ART JIT.
                repeat(2) {
                    benchScanner.decodeRaw(qrImg, w, h, allKinds)
                    benchScanner.decodeRaw(emptyImg, w, h, allKinds)
                }
                var qrNs = 0L
                var emptyNs = 0L
                repeat(10) {
                    val t0 = System.nanoTime()
                    benchScanner.decodeRaw(qrImg, w, h, allKinds)
                    qrNs += System.nanoTime() - t0
                    val t1 = System.nanoTime()
                    benchScanner.decodeRaw(emptyImg, w, h, allKinds)
                    emptyNs += System.nanoTime() - t1
                }
                Log.i(
                    "drip-camera",
                    "resolution ${w}x$h: smallestQr=${"%.1f".format(sharpFrac * 100)}% sharp (${sharpPx}px) / " +
                        "${"%.1f".format(blurFrac * 100)}% blurred (${blurPx}px), " +
                        "qrAvg=${"%.2f".format(qrNs / 10_000_000.0)}ms, emptyAvg=${"%.2f".format(emptyNs / 10_000_000.0)}ms",
                )
            }
        }
    },

    "camera_answer: permission, torch, photo capture, provider security and cache shelf" to {
        val deniedContext = object : ContextWrapper(activity) {
            override fun checkSelfPermission(permission: String) = PackageManager.PERMISSION_DENIED
        }
        val deniedScript = CamScript(deniedContext)
        val deniedCam = CameraAnswer(deniedScript.app)
        val photoKind = Kinds.maybe(PhotoKind)
        check(deniedScript.askTries(Kinds.nil, deniedCam::allow).startsWith("true,2")) { "allow without permission must fail .Denied" }
        check(deniedScript.askTries(photoKind) { deniedCam.photo(it, Facing.Back, 0L, 0L, photos) }.startsWith("true,2")) { "photo without permission must fail .Denied" }
        check(deniedScript.askTries(Kinds.nil, deniedCam::allow_audio).startsWith("true,2")) { "allow_audio without permission must fail .Denied" }
        // has_torch works without CAMERA permission.
        val torchAns = deniedScript.askCall(Kinds.bool) { deniedCam.has_torch(it, Facing.Back) }
        check(torchAns == "true" || torchAns == "false") { "has_torch returned $torchAns" }

        // Shelf bounds, eviction, and commit-failure + abort never double-decrements pending.
        val cache = File(activity.cacheDir, "test-cam-shelf")
        val shelf = PhotoShelf()
        val f1 = shelf.commit(cache, shelf.begin(cache, 4096, 0, 3), 4096L, 3 * 4096L)
        val f2 = shelf.commit(cache, shelf.begin(cache, 4096, 0, 3), 4096L, 3 * 4096L)
        val f3 = shelf.commit(cache, shelf.begin(cache, 4096, 0, 3), 4096L, 3 * 4096L)
        check(f1.exists() && f2.exists() && f3.exists())
        val f4 = shelf.commit(cache, shelf.begin(cache, 4096, 0, 3), 4096L, 3 * 4096L)
        check(!f1.exists() && f2.exists() && f4.exists())

        val p1 = shelf.begin(cache, 4096, 0, 3)
        val p2 = shelf.begin(cache, 4096, 0, 3)
        same(2, shelf.pendingCount, "two pending photos")
        // Delete p1 so commit throws, then abort(p1) must not decrement p2's slot.
        p1.delete()
        var threw = false
        try {
            shelf.commit(cache, p1, 4096L, 3 * 4096L)
        } catch (_: Exception) {
            threw = true
            shelf.abort(p1)
        }
        check(threw) { "expected commit on missing file to fail" }
        same(1, shelf.pendingCount, "commit fail + abort decrements pending only once")
        val p3 = shelf.begin(cache, 4096, 0, 3)
        val p4 = shelf.begin(cache, 4096, 0, 3)
        same(3, shelf.pendingCount, "cap still enforces 3 concurrent photos")
        var capThrew = false
        try {
            shelf.begin(cache, 4096, 0, 3)
        } catch (_: Exception) {
            capThrew = true
        }
        check(capThrew) { "4th concurrent photo must be rejected" }
        shelf.abort(p2); shelf.abort(p3); shelf.abort(p4)
        same(0, shelf.pendingCount, "all aborted")

        // Provider rejects unknown tokens and traversal.
        val provider = CameraFiles()
        same(null, provider.getType(Uri.parse("content://drip.demo.drip.camera.files/unknown")))
        same(null, provider.getType(Uri.parse("content://drip.demo.drip.camera.files/../secret")))

        // Photo capture flow with ActivityMonitor (cancel, valid JPEG, corrupt file, >20 MiB).
        val grantedContext = object : ContextWrapper(activity) {
            override fun checkSelfPermission(permission: String) = PackageManager.PERMISSION_GRANTED
        }
        val script = CamScript(grantedContext)
        script.app.activity = activity
        val cam = CameraAnswer(script.app)
        same("false,0,null,", script.askTries(Kinds.nil, cam::allow))
        same("false,0,null,", script.askTries(Kinds.nil, cam::allow_audio))

        // Zoom and exposure clamping, crop fallback, and range normalization.
        run {
            val ratioBounds = zoomBoundsOf(8f, 1f, 4f, true)
            same(1f, ratioBounds.min, "zoom min")
            same(4f, ratioBounds.max, "zoom max capped by range")
            same(true, ratioBounds.usesRatio, "zoom uses CONTROL_ZOOM_RATIO")
            same(4f, clampZoom(99.0, ratioBounds), "zoom clamped high")
            same(1f, clampZoom(0.1, ratioBounds), "zoom clamped low")
            same(1f, clampZoom(Double.NaN, ratioBounds), "NaN zoom")
            same(1f, clampZoom(Double.NEGATIVE_INFINITY, ratioBounds), "infinite zoom")

            val digitalBounds = zoomBoundsOf(6f, 1f, 1f, false)
            same(1f, digitalBounds.min, "crop min")
            same(6f, digitalBounds.max, "crop max")
            same(false, digitalBounds.usesRatio, "crop fallback")
            same(3f, clampZoom(3.0, digitalBounds), "crop zoom")
            val capped = zoomBoundsOf(3f, 1f, 8f, true)
            same(3f, capped.max, "range and digital max combine")
            val none = zoomBoundsOf(null, null, null, false)
            same(1f, none.min, "no camera zoom min")
            same(1f, none.max, "no camera zoom max")

            val full = Rect(0, 0, 400, 300)
            same(full, cropRegionForZoom(full, 1f), "zoom 1 crop")
            same(Rect(100, 75, 300, 225), cropRegionForZoom(full, 2f), "zoom 2 centered crop")
            val tiny = cropRegionForZoom(full, 1_000_000f)
            check(tiny.width() == 1 && tiny.height() == 1 && abs(tiny.centerX() - 200) <= 1 && abs(tiny.centerY() - 150) <= 1) {
                "extreme zoom crop: $tiny"
            }
            same(full, cropRegionForZoom(full, Float.NaN), "NaN crop")
            val offset = Rect(10, 20, 210, 120)
            same(Rect(60, 45, 160, 95), cropRegionForZoom(offset, 2f), "offset crop")

            val exposure = exposureBoundsOf(-12, 12, 1.0 / 6.0)
            same(-12, exposure.min, "exposure min")
            same(12, exposure.max, "exposure max")
            same(12, clampExposure(99L, exposure), "exposure clamp high")
            same(-12, clampExposure(-99L, exposure), "exposure clamp low")
            same(3, clampExposure(3L, exposure), "exposure in range")
            val swapped = exposureBoundsOf(6, -6, 0.5)
            same(-6, swapped.min, "swapped min")
            same(6, swapped.max, "swapped max")
            val noExposure = exposureBoundsOf(null, null, 0.25)
            same(0, clampExposure(5L, noExposure), "no exposure range")

            val z = queryZoom(activity, Facing.Back)
            check(z.min >= 1.0 && z.max >= z.min) { "zoom range: $z" }
            val e = queryExposure(activity, Facing.Back)
            check(e.min <= e.max && e.step >= 0.0) { "exposure range: $e" }

            val videoDir = File(activity.cacheDir, "test-video-shelf")
            val shelfV = VideoShelf()
            val pending = shelfV.begin(videoDir, 4096, 0, 1)
            same(1, shelfV.pendingCount, "video pending")
            pending.writeBytes(ByteArray(4096) { 9 })
            val keptV = shelfV.commit(videoDir, pending, 4096, 8192)
            check(keptV.exists() && keptV.extension == "mp4" && keptV.length() == 4096L) { "video committed: $keptV" }
            val aborted = shelfV.begin(videoDir, 4096, 0, 1)
            shelfV.abort(aborted)
            check(!aborted.exists()) { "video abort removes temp" }
            same(0, shelfV.pendingCount, "video pending cleared")
            videoDir.deleteRecursively()
        }

        var onStart: (Intent) -> ActivityResult = { ActivityResult(Activity.RESULT_CANCELED, null) }
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent): ActivityResult = onStart(intent)
        }
        runner.addMonitor(monitor)
        try {
            // 1. User cancels camera app -> nil.
            val cancelled = script.askTries(photoKind) { cam.photo(it, Facing.Back, 0L, 0L, photos) }
            check(cancelled.startsWith("false,") && cancelled.endsWith(",null")) { "cancel: $cancelled" }

            // 2. Camera app writes a valid JPEG to EXTRA_OUTPUT content URI -> Photo returned in private cache.
            onStart = { intent ->
                same(MediaStore.ACTION_IMAGE_CAPTURE, intent.action)
                val outUri = @Suppress("DEPRECATION") intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
                val bmp = Bitmap.createBitmap(64, 48, Bitmap.Config.ARGB_8888)
                activity.contentResolver.openOutputStream(outUri, "wt")!!.use {
                    check(bmp.compress(Bitmap.CompressFormat.JPEG, 90, it))
                }
                ActivityResult(Activity.RESULT_OK, Intent())
            }
            val captured = script.askTries(photoKind) { cam.photo(it, Facing.Back, 0L, 0L, photos) }
            check(captured.startsWith("false,") && "image/jpeg" in captured && "photo.jpg" in captured) { "captured: $captured" }

            // 3. Camera app writes non-image garbage -> rejected.
            onStart = { intent ->
                val outUri = @Suppress("DEPRECATION") intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
                activity.contentResolver.openOutputStream(outUri, "wt")!!.use { it.write("not a jpeg".toByteArray()) }
                ActivityResult(Activity.RESULT_OK, Intent())
            }
            val bad = script.askTries(photoKind) { cam.photo(it, Facing.Back, 0L, 0L, photos) }
            check(bad.startsWith("true,") && "readable photo" in bad) { "bad: $bad" }

            // 4. Out-of-range max_side / max_size rejected before launching camera.
            val badSide = script.askTries(photoKind) { cam.photo(it, Facing.Back, 10L, 0L, photos) }
            check(badSide.startsWith("true,") && "max_side" in badSide) { "badSide: $badSide" }
            val badSize = script.askTries(photoKind) { cam.photo(it, Facing.Back, 0L, 100L, photos) }
            check(badSize.startsWith("true,") && "max_size" in badSize) { "badSize: $badSize" }

            // 5. Resizing with max_side + max_size shrinks image and strips EXIF GPS metadata.
            //    Use patterned pixels so the JPEG exceeds 5,000 bytes; Android 8.0's ExifInterface
            //    fails to detect JPEG format on smaller files (AOSP bug #64684014).
            val exifSrc = File(activity.cacheDir, "cam-exif-src.jpg")
            val exifBmp = Bitmap.createBitmap(320, 240, Bitmap.Config.ARGB_8888)
            val pixels = IntArray(320 * 240) { i ->
                val x = i % 320
                val y = i / 320
                val r = ((x * 73 + y * 137) xor (x * y)) and 0xFF
                val g = ((x * 193 + y * 59) xor ((x + 17) * (y + 31))) and 0xFF
                val b = ((x * 37 + y * 211) xor ((x + 53) * (y + 7))) and 0xFF
                (0xFF shl 24) or (r shl 16) or (g shl 8) or b
            }
            exifBmp.setPixels(pixels, 0, 320, 0, 0, 320, 240)
            exifSrc.outputStream().use { check(exifBmp.compress(Bitmap.CompressFormat.JPEG, 95, it)) }
            exifBmp.recycle()
            ExifInterface(exifSrc.path).apply {
                setAttribute(ExifInterface.TAG_GPS_LATITUDE, "37/1,46/1,0/1")
                setAttribute(ExifInterface.TAG_GPS_LATITUDE_REF, "N")
                saveAttributes()
            }
            same("37/1,46/1,0/1", ExifInterface(exifSrc.path).getAttribute(ExifInterface.TAG_GPS_LATITUDE), "GPS EXIF present before shrink")
            val exifBytes = exifSrc.readBytes()
            exifSrc.delete()
            onStart = { intent ->
                val outUri = @Suppress("DEPRECATION") intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
                activity.contentResolver.openOutputStream(outUri, "wt")!!.use { out -> out.write(exifBytes) }
                ActivityResult(Activity.RESULT_OK, Intent())
            }
            val shrunk = script.askTries(photoKind) { cam.photo(it, Facing.Back, 128L, 50_000L, photos) }
            check(shrunk.startsWith("false,") && "image/jpeg" in shrunk && "photo.jpg" in shrunk) { "shrunk: $shrunk" }
            val photoDir = File(activity.cacheDir, "camera/photos")
            val newest = photoDir.listFiles()!!.maxByOrNull { it.lastModified() }!!
            val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(newest.path, opts)
            check(maxOf(opts.outWidth, opts.outHeight) <= 128) { "expected <= 128px, got ${opts.outWidth}x${opts.outHeight}" }
            check(newest.length() <= 50_000L) { "expected <= 50000 bytes, got ${newest.length()}" }
            same(null, ExifInterface(newest.path).getAttribute(ExifInterface.TAG_GPS_LATITUDE), "GPS EXIF stripped")
            // 6. Reopening EXTRA_OUTPUT in mode "rw" (e.g. EXIF write) must not truncate the photo.
            onStart = { intent ->
                val outUri = @Suppress("DEPRECATION") intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
                val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
                activity.contentResolver.openOutputStream(outUri, "wt")!!.use { out ->
                    check(bmp.compress(Bitmap.CompressFormat.JPEG, 90, out))
                }
                activity.contentResolver.openFileDescriptor(outUri, "rw")!!.use { pfd ->
                    check(pfd.statSize > 0L) { "opening rw truncated existing photo" }
                }
                ActivityResult(Activity.RESULT_OK, Intent())
            }
            val rwOk = script.askTries(photoKind) { cam.photo(it, Facing.Back, 0L, 0L, photos) }
            check(rwOk.startsWith("false,") && "image/jpeg" in rwOk) { "rw reopen failed: $rwOk" }

            // 7. PhotoShelf eviction succeeds even if Android cleared an older cached file.
            val shelfDir = File(activity.cacheDir, "cam-shelf-gone")
            val shelf = PhotoShelf()
            val t1 = shelf.begin(shelfDir, 4096, 0, 2)
            t1.writeBytes(ByteArray(4096) { 1 })
            val kept1 = shelf.commit(shelfDir, t1, 4096, 4096)
            check(kept1.delete())
            val t2 = shelf.begin(shelfDir, 4096, 0, 2)
            t2.writeBytes(ByteArray(4096) { 2 })
            val kept2 = shelf.commit(shelfDir, t2, 4096, 4096)
            check(kept2.exists() && kept2.length() == 4096L)
            shelfDir.deleteRecursively()
        } finally {
            runner.removeMonitor(monitor)
        }

        // Bounded `.Busy` recovery: never loops when `onCameraAvailable` never fires or spams.
        run {
            val retry = BusyRetry(3, 1000)
            // 1. Phone where `onCameraAvailable` never comes: at most 3 timed attempts (1s, 2s, 4s), then stops.
            same(1_000L, retry.onBusy(), "busy retry 1 delay")
            same(true, retry.consumeAttempt(), "busy retry 1 runs")
            same(2_000L, retry.onBusy(), "busy retry 2 delay")
            same(true, retry.consumeAttempt(), "busy retry 2 runs")
            same(4_000L, retry.onBusy(), "busy retry 3 delay")
            same(true, retry.consumeAttempt(), "busy retry 3 runs")
            same(null, retry.onBusy(), "busy retry stops after 3 attempts")
            same(false, retry.consumeAttempt(), "no 4th attempt")
            same(3, retry.attempts, "exact attempt count")

            // 2. Reset on Ready / foreground return restores the 3-attempt budget.
            retry.reset()
            same(0, retry.attempts, "attempts reset")
            // Spurious `onCameraAvailable` spam while camera keeps failing `.Busy` also caps at 3.
            var ran = 0
            repeat(10) {
                if (retry.onBusy() != null && retry.consumeAttempt()) ran++
            }
            same(3, ran, "spurious availability spam capped at 3")
        }
    },

    "cam: live camera2 preview, transform, decode metrics, rotation, background and permission" to {
        // 1. Verify transform matrix has 1:1 non-stretched aspect ratio across all 4 rotations & view shapes.
        for (deg in listOf(0, 90, 180, 270)) {
            for ((vw, vh) in listOf(300f to 300f, 800f to 400f, 360f to 720f)) {
                val m = CameraPreview.computeTransform(vw, vh, 1280, 720, 90, deg)
                val pts = floatArrayOf(0f, 0f, vw, 0f, 0f, vh)
                m.mapPoints(pts)
                val outW = hypot((pts[2] - pts[0]).toDouble(), (pts[3] - pts[1]).toDouble())
                val outH = hypot((pts[4] - pts[0]).toDouble(), (pts[5] - pts[1]).toDouble())
                val rot = deg == 90 || deg == 270
                val expectedRatio = if (rot) 1280.0 / 720.0 else 720.0 / 1280.0
                val actualRatio = if (rot) outH / outW else outW / outH
                check(abs(actualRatio - expectedRatio) < 0.02) {
                    "stretch at deg=$deg view=${vw}x$vh: actual=$actualRatio expected=$expectedRatio"
                }
            }
        }

        // 2. If CAMERA permission isn't granted yet (e.g. standalone run after tools/android-test revoke),
        // verify the screen shows state:denied first, then grant permission and restart.
        if (activity.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            shows("state:denied")
            restart {
                if (Build.VERSION.SDK_INT >= 28) {
                    runner.uiAutomation.grantRuntimePermission("drip.demo", Manifest.permission.CAMERA)
                } else {
                    runner.uiAutomation.executeShellCommand("pm grant drip.demo ${Manifest.permission.CAMERA}").close()
                }
            }
            until("camera granted") {
                activity.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
            }
        }

        // 3. Real camera2 opens and reaches Ready on the emulator, streaming real frames at 1280x720 <= ~15 fps.
        shows("state:ready")
        val preview = main { findCameraPreview(activity.window.decorView) }
            ?: error("CameraPreview not found in view tree")
        until("camera2 delivers real frames", seconds = 10) { preview.framesReceived >= 3 && preview.framesAnalyzed >= 2 }
        val aSize = preview.activeAnalysisSize
        Log.i("drip-camera", "active preview=${preview.activePreviewSize}, analysis=$aSize")

        // Verify analysis rate cap (~15 fps max over 1 second of live streaming).
        val rateStart = preview.framesAnalyzed
        SystemClock.sleep(1_000)
        val rateDelta = preview.framesAnalyzed - rateStart
        Log.i("drip-camera", "live analysis rate: $rateDelta frames/sec")
        check(rateDelta <= 17) { "analysis rate exceeded ~15 fps cap: $rateDelta/s" }

        // 4. Measure emulator performance + compare late UI frames with LIVE camera vs PAUSED camera.
        fun measureUiFrames(label: String): Pair<Int, Int> {
            val late = AtomicInteger(0)
            val total = AtomicInteger(0)
            val durationsMs = ArrayList<Double>(32)
            val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
                total.incrementAndGet()
                val ns = metrics.getMetric(FrameMetrics.TOTAL_DURATION)
                if (ns > 16_666_667L) late.incrementAndGet()
                synchronized(durationsMs) { durationsMs.add(ns / 1_000_000.0) }
            }
            main { activity.window.addOnFrameMetricsAvailableListener(listener, Handler(Looper.getMainLooper())) }
            try {
                repeat(20) {
                    main { activity.window.decorView.invalidate() }
                    SystemClock.sleep(50)
                }
                SystemClock.sleep(100)
            } finally {
                main { activity.window.removeOnFrameMetricsAvailableListener(listener) }
            }
            val sorted = synchronized(durationsMs) { durationsMs.sorted() }
            val median = if (sorted.isNotEmpty()) sorted[sorted.size / 2] else 0.0
            Log.i("drip-camera", "ui frames ($label): late=${late.get()}/${total.get()}, median=${"%.2f".format(median)}ms")
            return late.get() to total.get()
        }

        val memBefore = Runtime.getRuntime().run { totalMemory() - freeMemory() }
        val framesBefore = preview.framesAnalyzed
        val nanosBefore = preview.totalDecodeNanos
        val (liveLate, liveTotal) = measureUiFrames("live-camera")
        val memAfter = Runtime.getRuntime().run { totalMemory() - freeMemory() }
        val deltaFrames = (preview.framesAnalyzed - framesBefore).coerceAtLeast(1)
        val avgMs = (preview.totalDecodeNanos - nanosBefore).toDouble() / deltaFrames / 1_000_000.0
        val maxMs = preview.maxDecodeNanos.toDouble() / 1_000_000.0
        Log.i(
            "drip-camera",
            "emulator metrics (live ${aSize?.width}x${aSize?.height}): avg=${"%.2f".format(avgMs)}ms/frame, " +
                "max=${"%.2f".format(maxMs)}ms, frames=$deltaFrames, heapDelta=${(memAfter - memBefore) / 1024}KB, " +
                "liveUiLate=$liveLate/$liveTotal",
        )

        // 5. End-to-end decoding into Drip UI + 2s duplicate suppression + 1D 2-frame consensus.
        val (g1, d1) = TestQrEncoder.encode("TICKET-42", 2, QrTables.EC_M)
        val img1 = renderQrImage(g1, d1, 480, 480, 7f)
        preview.onlyInjected = true
        SystemClock.sleep(100) // A live frame that is on its way may still come.
        preview.injectFrame(img1, 480, 480)
        shows("code:TICKET-42")
        val countAfterFirst = main { renderer.view.words().firstOrNull { it.startsWith("count:") } }
        check(countAfterFirst != null && countAfterFirst != "count:0") { "expected positive count, got $countAfterFirst" }
        // Same code again within 2s must be suppressed.
        preview.injectFrame(img1, 480, 480)
        SystemClock.sleep(250)
        same(countAfterFirst, main { renderer.view.words().firstOrNull { it.startsWith("count:") } }, "duplicate code suppressed")

        // Different code (Code 128): 1st frame alone must NOT emit; 2nd frame within 1s MUST emit.
        val (bcImg, bw, bh) = TestBarcodeEncoder.render(TestBarcodeEncoder.code128Bits("PARCEL-99"), scale = 2, width = 520, height = 220)
        preview.injectFrame(bcImg, bw, bh)
        SystemClock.sleep(200)
        same(countAfterFirst, main { renderer.view.words().firstOrNull { it.startsWith("count:") } }, "1D single frame held back")
        preview.injectFrame(bcImg, bw, bh)
        shows("code:PARCEL-99")
        val expectedNext = "count:${countAfterFirst!!.removePrefix("count:").toInt() + 1}"
        shows(expectedNext)
        preview.onlyInjected = false

        // 6. Pause: compare UI frames with paused camera + verify worker wakes 0 times while paused.
        press("Pause")
        shows("state:paused")
        until("camera closed when paused", seconds = 5) { !preview.isCameraOpen }
        measureUiFrames("paused-camera")
        val wakesBefore = preview.workerWakeCount
        SystemClock.sleep(650)
        same(wakesBefore, preview.workerWakeCount, "worker must not wake while paused")

        press("Resume")
        shows("state:ready")
        until("camera open when resumed", seconds = 5) { preview.isCameraOpen }

        // 7. Stale-generation callbacks must not corrupt active state, and rapid pause/resume stays Ready.
        val oldGen = preview.currentGenerationForTest() - 1
        preview.simulateCallbackForTest(oldGen, isDisconnect = true)
        preview.simulateCallbackForTest(oldGen, isDisconnect = false, errorCode = CameraDevice.StateCallback.ERROR_CAMERA_IN_USE)
        SystemClock.sleep(200)
        shows("state:ready")
        val rng = Random(77L)
        repeat(4) {
            press("Pause")
            SystemClock.sleep(rng.nextInt(100).toLong())
            press("Resume")
            SystemClock.sleep(rng.nextInt(120).toLong())
        }
        shows("state:ready")
        until("camera open after rapid pause/resume", seconds = 5) { preview.isCameraOpen }

        // 8. camera.scan(): two different codes back-to-back must NOT pop the screen below.
        press("Scan sheet")
        shows("host-screen")
        press("Open scan")
        shows("Point the camera at a code")
        val scanPreview = main { findCameraPreview(activity.window.decorView) }
            ?: error("ScanScreen CameraPreview not found")
        main {
            scanPreview.emitCodeForTest(Code(Kind.Qr, "FIRST"))
            scanPreview.emitCodeForTest(Code(Kind.Qr, "SECOND"))
        }
        shows("host-screen")
        shows("scanned:FIRST")
        press("Back")
        shows("state:ready")
        val activePreview = main { findCameraPreview(activity.window.decorView) }
            ?: error("Scanner CameraPreview not found after Back")

        // 9. Rotate the phone (90°, 270°, back to 0°): camera stays Ready without crash or stretch.
        runner.uiAutomation.setRotation(android.app.UiAutomation.ROTATION_FREEZE_90)
        SystemClock.sleep(500)
        shows("state:ready")
        runner.uiAutomation.setRotation(android.app.UiAutomation.ROTATION_FREEZE_270)
        SystemClock.sleep(500)
        shows("state:ready")
        runner.uiAutomation.setRotation(android.app.UiAutomation.ROTATION_FREEZE_0)
        SystemClock.sleep(500)
        shows("state:ready")

        // 10. Go to background (HOME) and come back: camera closes in background and reopens on return.
        runner.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        until("camera closed in background", seconds = 5) { !activePreview.isCameraOpen }
        shows("state:paused")
        runner.uiAutomation.executeShellCommand("am start -n drip.demo/.DemoActivity").close()
        until("camera reopened on return", seconds = 10) { activePreview.isCameraOpen }
        shows("state:ready")

        // 11. Android 12+ sensor privacy toggle: turning camera off and back on recovers cleanly.
        if (Build.VERSION.SDK_INT >= 31) {
            try {
                runner.uiAutomation.executeShellCommand("cmd sensor_privacy enable 0 camera").close()
                SystemClock.sleep(600)
            } finally {
                runner.uiAutomation.executeShellCommand("cmd sensor_privacy disable 0 camera").close()
            }
            runner.uiAutomation.executeShellCommand("am start -n drip.demo/.DemoActivity").close()
            shows("state:ready")
            val rxBefore = activePreview.framesReceived
            until("camera streams again after sensor privacy off", seconds = 10) {
                activePreview.framesReceived > rxBefore + 2
            }
        }

        // 12. Zoom, exposure and video recording on a live preview.
        press("Pause")
        until("main preview paused before controls test", seconds = 5) { !activePreview.isCameraOpen }
        run {
            val controlsRoot = main { activity.window.decorView as ViewGroup }
            val controlsApp = App(activity).apply { this.activity = activity }
            val controls = CameraPreview(controlsApp)
            main {
                controlsRoot.addView(controls.view, ViewGroup.LayoutParams(240, 240))
                controls.showForTest()
            }
            until("controls preview opens camera", seconds = 10) { controls.isCameraOpen }
            until("controls preview streams frames", seconds = 10) { controls.framesReceived >= 2 }
            val zoomRange = queryZoom(activity, Facing.Back)
            val expRange = queryExposure(activity, Facing.Back)
            check(zoomRange.min >= 1.0 && zoomRange.max >= zoomRange.min) { "emulator zoom range: $zoomRange" }
            check(expRange.min <= expRange.max && expRange.step >= 0.0) { "emulator exposure range: $expRange" }

            main { controls.showForTest(zoom = 1e9, exposure = expRange.max + 100) }
            until("zoom clamps to max", seconds = 5) { abs(controls.activeZoomRatio - zoomRange.max) < 0.01 }
            until("exposure clamps to max", seconds = 5) { controls.activeExposureSteps.toLong() == expRange.max }
            main { controls.showForTest(zoom = -5.0, exposure = expRange.min - 100) }
            until("zoom clamps to min", seconds = 5) { abs(controls.activeZoomRatio - zoomRange.min) < 0.01 }
            until("exposure clamps to min", seconds = 5) { controls.activeExposureSteps.toLong() == expRange.min }
            main { controls.showForTest(zoom = 1.0, exposure = 0L) }
            until("zoom and exposure reset", seconds = 5) {
                abs(controls.activeZoomRatio - 1.0) < 0.01 && controls.activeExposureSteps == 0
            }

            // Manual start and stop delivers an MP4 in the private cache and restores preview streaming.
            val clipRef = AtomicReference<Video?>(null)
            val clipDone = AtomicBoolean(false)
            val onClip: (Video?) -> Unit = { video ->
                clipRef.set(video)
                clipDone.set(true)
            }
            main { controls.showForTest(recording = true, limits = videoLimits, onVideo = onClip) }
            until("video recording starts", seconds = 10) { controls.isRecording }
            SystemClock.sleep(1_200)
            main { controls.showForTest(recording = false, limits = videoLimits, onVideo = onClip) }
            until("video recording stops and delivers", seconds = 10) { clipDone.get() && !controls.isRecording }
            val clip = clipRef.get() ?: error("manual stop must deliver a Video")
            check(clip.name == "video.mp4" && clip.mime == "video/mp4" && clip.size > 0L) { "video metadata: $clip" }
            val clipFile = File(clip.file.path)
            check(clipFile.isFile && clipFile.length() == clip.size) { "video file: $clipFile" }
            check(clipFile.canonicalPath.contains("camera-video")) { "video path: ${clipFile.path}" }
            val header = ByteArray(12)
            clipFile.inputStream().use { input ->
                var read = 0
                while (read < header.size) {
                    val n = input.read(header, read, header.size - read)
                    if (n <= 0) break
                    read += n
                }
            }
            check(String(header, 4, 4, Charsets.US_ASCII) == "ftyp") { "not an MP4: ${header.contentToString()}" }
            val framesAfterStop = controls.framesReceived
            until("preview resumes after recording", seconds = 10) { controls.framesReceived > framesAfterStop }

            // Duration limit stops by itself and delivers the clip.
            val autoRef = AtomicReference<Video?>(null)
            val autoDone = AtomicBoolean(false)
            val onAuto: (Video?) -> Unit = { video ->
                autoRef.set(video)
                autoDone.set(true)
            }
            val shortLimits = VideoLimits(duration = 1_200L, bytes = 100L shl 20, cache = 200L shl 20, reserve = 2L shl 20)
            main { controls.showForTest(recording = true, limits = shortLimits, onVideo = onAuto) }
            until("auto-limited recording starts", seconds = 10) { controls.isRecording }
            until("duration limit stops recording and delivers", seconds = 10) { autoDone.get() && !controls.isRecording }
            val autoClip = autoRef.get() ?: error("duration limit must deliver a Video")
            check(autoClip.size > 0L && File(autoClip.file.path).isFile) { "auto clip: $autoClip" }
            val framesAfterAuto = controls.framesReceived
            until("preview resumes after auto stop", seconds = 10) { controls.framesReceived > framesAfterAuto }

            // Pausing cancels a recording and deletes its partial temp file without leaking it.
            main { controls.showForTest(recording = false, onState = {}) }
            SystemClock.sleep(100)
            main { controls.showForTest(recording = true, limits = videoLimits, onState = {}) }
            until("recording starts before cancel", seconds = 10) { controls.isRecording }
            SystemClock.sleep(300)
            check(CameraFiles.videos.pendingCount >= 1) { "expected pending video temp" }
            main { controls.showForTest(recording = true, paused = true, limits = videoLimits, onState = {}) }
            until("pause cancels recording and cleans temp", seconds = 10) {
                !controls.isRecording && !controls.isCameraOpen && CameraFiles.videos.pendingCount == 0
            }

            // gone() closes the preview and cancels a recording even while still attached.
            val framesBeforeReopen = controls.framesReceived
            main { controls.showForTest(recording = false, paused = false, onState = {}) }
            until("controls preview reopens", seconds = 10) { controls.framesReceived > framesBeforeReopen }
            main { controls.showForTest(recording = true, limits = videoLimits, onState = {}) }
            until("close cancels recording start", seconds = 10) { controls.isRecording }
            SystemClock.sleep(300)
            check(CameraFiles.videos.pendingCount >= 1) { "expected pending video temp before close" }
            main { controls.gone() }
            until("gone cancels recording and cleans temp", seconds = 10) {
                !controls.isRecording && !controls.isCameraOpen && CameraFiles.videos.pendingCount == 0
            }
            main { controlsRoot.removeView(controls.view) }

            // Optional audio is guarded by RECORD_AUDIO: a denied request finishes with nil and starts nothing.
            val deniedContext = object : ContextWrapper(activity) {
                override fun checkSelfPermission(permission: String): Int =
                    if (permission == Manifest.permission.RECORD_AUDIO) PackageManager.PERMISSION_DENIED else super.checkSelfPermission(permission)
                override fun getApplicationContext(): Context = this
            }
            val deniedApp = App(deniedContext).apply { this.activity = activity }
            val deniedPreview = CameraPreview(deniedApp)
            val deniedRef = AtomicReference<Video?>(null)
            val deniedDone = AtomicBoolean(false)
            val onDenied: (Video?) -> Unit = { video ->
                deniedRef.set(video)
                deniedDone.set(true)
            }
            main {
                controlsRoot.addView(deniedPreview.view, ViewGroup.LayoutParams(240, 240))
                deniedPreview.showForTest(recording = false, audio = true, onVideo = onDenied)
            }
            until("audio-denied preview opens", seconds = 10) { deniedPreview.isCameraOpen }
            until("audio-denied preview streams", seconds = 10) { deniedPreview.framesReceived >= 1 }
            main { deniedPreview.showForTest(recording = true, audio = true, onVideo = onDenied) }
            until("audio-denied recording reports nil", seconds = 5) { deniedDone.get() }
            check(deniedRef.get() == null && !deniedPreview.isRecording) { "audio must be denied without permission" }
            main {
                deniedPreview.gone()
                controlsRoot.removeView(deniedPreview.view)
            }
        }

        // 13. Rapid attach/detach stress test (0..600 ms pauses): camera and thread must be completely free after detach.
        val stressApp = App(activity).apply { this.activity = activity }
        val stressPreview = CameraPreview(stressApp)
        val root = main { activity.window.decorView as ViewGroup }
        val stressRng = Random(12345L)
        repeat(12) { cycle ->
            main {
                root.addView(stressPreview.view, ViewGroup.LayoutParams(240, 240))
                stressPreview.showForTest()
            }
            val pauseMs = if (cycle < 3) 0L else stressRng.nextInt(601).toLong()
            if (pauseMs > 0L) SystemClock.sleep(pauseMs)
            main { root.removeView(stressPreview.view) }
            if (cycle % 3 == 0) SystemClock.sleep(stressRng.nextInt(80).toLong())
        }
        until("stress preview closes camera and quits handler thread", seconds = 10) {
            !stressPreview.isCameraOpen && !stressPreview.hasCameraThread
        }
        // Prove the back camera is genuinely free by opening and closing it directly with CameraManager.
        val mgr = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val backId = mgr.cameraIdList.first { id ->
            mgr.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
        }
        val probeThread = HandlerThread("camera-free-probe").apply { start() }
        val opened = CountDownLatch(1)
        val probeErr = AtomicReference<String?>(null)
        try {
            mgr.openCamera(
                backId,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(device: CameraDevice) {
                        device.close()
                        opened.countDown()
                    }
                    override fun onDisconnected(device: CameraDevice) {
                        device.close()
                        probeErr.set("disconnected")
                        opened.countDown()
                    }
                    override fun onError(device: CameraDevice, error: Int) {
                        device.close()
                        probeErr.set("error=$error")
                        opened.countDown()
                    }
                },
                Handler(probeThread.looper),
            )
            check(opened.await(10, TimeUnit.SECONDS)) { "camera stayed stuck after rapid attach/detach" }
            same(null, probeErr.get(), "back camera must be free after detach")
        } finally {
            probeThread.quitSafely()
        }

        // 13. CameraPreview.gone() releases the live camera even while still attached to a window.
        val gonePreview = CameraPreview(stressApp)
        main {
            root.addView(gonePreview.view, ViewGroup.LayoutParams(240, 240))
            gonePreview.showForTest()
        }
        until("gonePreview opens camera", seconds = 10) { gonePreview.isCameraOpen }
        main { gonePreview.gone() }
        until("gone() closes camera and quits handler thread", seconds = 10) {
            !gonePreview.isCameraOpen && !gonePreview.hasCameraThread
        }
        main { root.removeView(gonePreview.view) }
    },
)
