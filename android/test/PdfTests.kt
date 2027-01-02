package drip.test

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import drip.plugin.App
import drip.plugin.Image
import drip.plugin.Outlet
import drip.plugin.Slots
import drip.plugin.Tries
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import plugin.pdf.Limits
import plugin.pdf.PageSize
import plugin.pdf.PdfFile
import plugin.pdf.PdfFileKind
import plugin.pdf_android.PdfAnswer

private class PdfOutcome(
    val file: PdfFile? = null,
    val failed: Boolean = false,
    val kind: Long = 0,
    val message: String = "",
)

private class PdfCall(world: World) : Outlet {
    val app = App(world.activity.applicationContext).also { it.outlet = this }
    private val got = LinkedBlockingQueue<PdfOutcome>()
    private val pdf = PdfAnswer(app)
    private var calls = 0L

    override fun answer(call: Long, results: List<Any?>) {
        if (results[0] == true) {
            got += PdfOutcome(
                failed = true,
                kind = results.getOrNull(1) as? Long ?: -1L,
                message = results.getOrNull(3) as? String ?: "",
            )
            return
        }
        val value = results.getOrNull(4) ?: run {
            got += PdfOutcome(failed = true, kind = -1L, message = "no result")
            return
        }
        got += PdfOutcome(file = PdfFileKind.read(Slots(mutableListOf(value))))
    }

    override fun happened(event: String, inputs: List<Any?>) {}

    override fun trouble(why: String) {
        got += PdfOutcome(failed = true, kind = -1L, message = why)
    }

    fun ask(
        pages: List<Image>,
        name: String = "document.pdf",
        pageSize: PageSize? = null,
        limits: Limits = Limits(32L shl 20, 0L, 100L, 4096L),
    ): PdfOutcome {
        val number = ++calls
        app.begins(number)
        pdf.from_images(Tries(number, app, "test", false, PdfFileKind), pages, name, pageSize, limits)
        return got.poll(5, TimeUnit.SECONDS) ?: throw Wrong("pdf answered nothing")
    }
}

private fun World.pdfPicture(name: String, width: Int, height: Int, colour: Int): File {
    val folder = File(activity.applicationContext.cacheDir, "pdf-test-inputs").apply { mkdirs() }
    val file = File(folder, name)
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    try {
        bitmap.eraseColor(colour)
        FileOutputStream(file).use { out ->
            check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)) { "could not write $name" }
        }
    } finally {
        bitmap.recycle()
    }
    return file
}

private fun withPdf(file: File, test: (PdfRenderer) -> Unit) {
    val head = file.inputStream().use { input ->
        val bytes = ByteArray(5)
        check(input.read(bytes) == bytes.size) { "short PDF" }
        bytes.decodeToString()
    }
    same("%PDF-", head, "PDF header")
    val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    val renderer = try {
        PdfRenderer(descriptor)
    } catch (why: Throwable) {
        descriptor.close()
        throw why
    }
    try {
        test(renderer)
    } finally {
        try {
            renderer.close()
        } catch (_: Exception) {
        }
        try {
            descriptor.close()
        } catch (_: Exception) {
        }
    }
}

private fun World.checkPage(renderer: PdfRenderer, at: Int, width: Int, height: Int, colour: Int) {
    val page = renderer.openPage(at)
    try {
        same(width, page.width, "page $at width")
        same(height, page.height, "page $at height")
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        try {
            bitmap.eraseColor(Color.WHITE)
            page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
            val pixel = bitmap.getPixel(width / 2, height / 2)
            val red = Color.red(pixel)
            val green = Color.green(pixel)
            val blue = Color.blue(pixel)
            val wantRed = Color.red(colour) > 200
            val right = if (wantRed) red > 160 && green < 100 && blue < 100 else blue > 160 && red < 100 && green < 100
            check(right) { "page $at is #${Integer.toHexString(pixel)}" }
        } finally {
            bitmap.recycle()
        }
    } finally {
        page.close()
    }
}

val pdfTests: List<Pair<String, World.() -> Unit>> = listOf(
    "pdf: makes a multi-page PDF readable by PdfRenderer, fits page sizes, enforces limits and cache" to {
        val context = activity.applicationContext
        File(context.cacheDir, "pdf").deleteRecursively()
        File(context.cacheDir, "pdf-test-inputs").deleteRecursively()
        val red = pdfPicture("red.png", 100, 150, Color.RED)
        val blue = pdfPicture("blue.png", 200, 100, Color.BLUE)
        val one = Image(red.path)
        val two = Image(blue.path)
        val call = PdfCall(this)

        val auto = call.ask(listOf(one, two), name = "report.pdf")
        val autoFile = auto.file ?: throw Wrong("auto PDF failed: ${auto.message}")
        same("report.pdf", autoFile.name)
        same("application/pdf", autoFile.mime)
        check(autoFile.size > 0) { "empty PDF size" }
        withPdf(File(autoFile.file.path)) { renderer ->
            same(2, renderer.pageCount)
            checkPage(renderer, 0, 100, 150, Color.RED)
            checkPage(renderer, 1, 200, 100, Color.BLUE)
        }

        val sized = call.ask(listOf(one), name = "sized.pdf", pageSize = PageSize(300L, 200L))
        val sizedFile = sized.file ?: throw Wrong("sized PDF failed: ${sized.message}")
        withPdf(File(sizedFile.file.path)) { renderer ->
            same(1, renderer.pageCount)
            checkPage(renderer, 0, 300, 200, Color.RED)
        }

        val empty = call.ask(emptyList())
        check(empty.failed && empty.kind == 4L && empty.message == "There are no pages") { "empty: $empty" }
        val badName = call.ask(listOf(one), name = "../escape.pdf")
        check(badName.failed && badName.kind == 4L && badName.message == "The file name isn't valid") { "name: $badName" }
        val slashName = call.ask(listOf(one), name = "a/b.pdf")
        check(slashName.failed && slashName.kind == 4L && slashName.message == "The file name isn't valid") { "slash: $slashName" }
        val many = call.ask(listOf(one, two), limits = Limits(32L shl 20, 0L, 1L, 4096L))
        check(many.failed && many.kind == 4L && many.message == "At most 1 pages") { "many: $many" }
        val huge = call.ask(listOf(one), limits = Limits(32L shl 20, 0L, 100L, 64L))
        check(huge.failed && huge.kind == 4L && huge.message == "A page image is too large") { "huge: $huge" }
        val pageBig = call.ask(listOf(one), pageSize = PageSize(500L, 100L), limits = Limits(32L shl 20, 0L, 100L, 300L))
        check(pageBig.failed && pageBig.kind == 4L && pageBig.message == "The page size is too large") { "page: $pageBig" }
        val pageZero = call.ask(listOf(one), pageSize = PageSize(0L, 100L))
        check(pageZero.failed && pageZero.kind == 4L && pageZero.message == "The page size must be positive") { "zero: $pageZero" }
        val missing = call.ask(listOf(Image(File(context.cacheDir, "missing.png").path)))
        check(missing.failed && missing.kind == 4L && missing.message == "A page image can't be read") { "missing: $missing" }
        val escape = call.ask(listOf(Image(File(context.cacheDir, "../outside.png").path)))
        check(escape.failed && escape.kind == 4L && escape.message == "A page image can't be read") { "escape: $escape" }
        val noRoom = call.ask(listOf(one), limits = Limits(0L, 0L, 100L, 4096L))
        check(noRoom.failed && noRoom.kind == 3L) { "cache: $noRoom" }
        val reserve = call.ask(listOf(one), limits = Limits(32L shl 20, Long.MAX_VALUE / 4, 100L, 4096L))
        check(reserve.failed && reserve.kind == 3L) { "reserve: $reserve" }

        // A new document evicts the oldest finished one when the cache is too small for both.
        val first = call.ask(listOf(one), name = "first.pdf")
        val firstFile = File((first.file ?: throw Wrong("first failed")).file.path)
        val firstCost = maxOf(firstFile.length(), 4096L)
        val second = call.ask(listOf(one), name = "second.pdf", limits = Limits(firstCost + 4095L, 0L, 100L, 4096L))
        val secondFile = File((second.file ?: throw Wrong("second failed: ${second.message}")).file.path)
        check(secondFile.isFile && !firstFile.exists()) { "the old PDF stayed" }
        check(File(context.cacheDir, "pdf").listFiles().orEmpty().none { it.name.endsWith(".tmp") }) { "a temp file stayed" }
        same(emptyList<String>(), drip.demo.DemoActivity.troubles.toList(), "troubles")
    },
)
