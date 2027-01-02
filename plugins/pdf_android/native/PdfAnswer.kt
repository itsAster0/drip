package plugin.pdf_android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.pdf.PdfDocument
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Image
import drip.plugin.Tries
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.UUID
import plugin.pdf.Limits
import plugin.pdf.PageSize
import plugin.pdf.Pdf
import plugin.pdf.PdfFile

private class PdfProblem(val why: Error) : Exception()

/** A source picture: a file in the app's folders, or an asset such as `pictures/photo.png`. */
private class PdfSource(val file: File?, val asset: String?)

private class PdfPage(val source: PdfSource, val width: Int, val height: Int)

private object PdfShelf {
    private const val BLOCK = 4096L // fixed: minimum disk block charge
    private const val FOLDER = "pdf"
    private val lock = Any()

    fun prepare(context: Context, cache: Long, reserve: Long): File {
        synchronized(lock) {
            if (cache < BLOCK) throw PdfProblem(Error.Full)
            if (reserve < 0L) throw PdfProblem(Error.Full)
            val root = File(context.applicationContext.cacheDir, FOLDER)
            if (!root.exists() && !root.mkdirs()) throw PdfProblem(Error.Full)
            // Drop leftovers from a killed run and make room under the reserve first.
            val now = System.currentTimeMillis()
            val all = root.listFiles().orEmpty()
            for (file in all) {
                if (file.isFile && file.name.endsWith(".tmp") && now - file.lastModified() > 60 * 60 * 1000L) { // fixed: an hour before a stray temporary file is removed
                    file.delete()
                }
            }
            val kept = oldPdfs(root).toMutableList()
            if (!hasRoom(root, reserve)) {
                val possible = root.usableSpace + kept.sumOf { it.length() }
                if (possible < reserve || possible - reserve < BLOCK) throw PdfProblem(Error.Full)
                while (kept.isNotEmpty() && !hasRoom(root, reserve)) {
                    val old = kept.removeAt(0)
                    if (!old.delete()) throw PdfProblem(Error.Full)
                }
            }
            if (!hasRoom(root, reserve)) throw PdfProblem(Error.Full)
            return root
        }
    }

    fun temp(root: File): File = File(root, "part-${UUID.randomUUID().toString().replace("-", "")}.tmp")

    fun commit(root: File, temp: File, cache: Long, reserve: Long): File {
        synchronized(lock) {
            val cost = maxOf(temp.length(), BLOCK)
            if (cost > cache) throw PdfProblem(Error.Full)
            val others = oldPdfs(root)
            val sizes = HashMap<File, Long>()
            var used = 0L
            for (file in others) {
                val each = maxOf(file.length(), BLOCK)
                sizes[file] = each
                used += each
            }
            val queue = others.toMutableList()
            while (queue.isNotEmpty() && (used + cost > cache || !hasRoom(root, reserve))) {
                val old = queue.removeAt(0)
                val each = sizes.getValue(old)
                if (!old.delete()) throw PdfProblem(Error.Full)
                used -= each
            }
            if (used + cost > cache || !hasRoom(root, reserve)) throw PdfProblem(Error.Full)
            val target = File(root, "${UUID.randomUUID().toString().replace("-", "")}.pdf")
            if (!temp.renameTo(target)) throw PdfProblem(Error.Full)
            return target
        }
    }

    private fun hasRoom(root: File, reserve: Long): Boolean = root.usableSpace >= reserve && root.usableSpace - reserve >= BLOCK

    /** Completed documents, oldest first. Temporary files are ignored. */
    private fun oldPdfs(root: File): List<File> =
        root.listFiles { file -> file.isFile && file.name.endsWith(".pdf") }
            .orEmpty()
            .sortedWith(compareBy<File> { it.lastModified() }.thenBy { it.name })
}

private fun cleanName(raw: String): String? {
    if (raw.isEmpty() || raw.length > 120) return null // fixed: longest name to show
    var count = 0
    var at = 0
    while (at < raw.length) {
        val point = raw.codePointAt(at)
        at += Character.charCount(point)
        count++
        if (count > 120) return null // fixed: longest name to show
        if (point == '/'.code || point == '\\'.code || point == 0 || Character.isISOControl(point) ||
            point in 0xd800..0xdfff || point == 0x061c || point in 0x200e..0x200f ||
            point in 0x202a..0x202e || point in 0x2066..0x2069
        ) {
            return null
        }
    }
    if (raw.isBlank() || raw == "." || raw == ".." || raw.contains("..")) return null
    return raw
}

private fun insideFolder(file: File, folder: File): Boolean = try {
    val path = file.canonicalFile.path
    val root = folder.canonicalFile.path
    path == root || path.startsWith("$root${File.separator}")
} catch (_: IOException) {
    false
}

private fun resolve(context: Context, image: Image): PdfSource? {
    val raw = image.path
    if (raw.isEmpty() || raw.length > 4096) return null // fixed: longer than any path of the app
    if (raw.any { it == '\u0000' || Character.isISOControl(it) }) return null
    if (raw.contains("..")) return null
    if (raw.startsWith("/")) {
        val file = File(raw)
        if (!file.isFile || !file.canRead()) return null
        val canonical = try {
            file.canonicalFile
        } catch (_: IOException) {
            return null
        }
        val roots = listOf(context.cacheDir, context.filesDir, context.noBackupFilesDir, context.codeCacheDir)
        if (!roots.any { insideFolder(canonical, it) }) return null
        return PdfSource(canonical, null)
    }
    if (raw.contains('\\')) return null
    val parts = raw.split('/')
    if (parts.any { it.isEmpty() || it == "." || it == ".." }) return null
    return PdfSource(null, raw)
}

private fun decode(context: Context, source: PdfSource, options: BitmapFactory.Options): Bitmap? {
    val file = source.file
    if (file != null) return BitmapFactory.decodeFile(file.path, options)
    val asset = source.asset ?: return null
    return try {
        context.assets.open(asset).use { BitmapFactory.decodeStream(it, null, options) }
    } catch (_: IOException) {
        null
    }
}

private fun looksPdf(file: File): Boolean = try {
    val head = ByteArray(5) // fixed: the PDF signature has five bytes
    val count = FileInputStream(file).use { it.read(head) }
    count == head.size && head.decodeToString() == "%PDF-"
} catch (_: IOException) {
    false
}

class PdfAnswer(private val app: App) : Pdf {
    override fun from_images(call: Tries<PdfFile>, pages: List<Image>, name: String, page_size: PageSize?, limits: Limits) {
        if (pages.isEmpty()) return call.fail(Error.Failed("There are no pages"))
        if (pages.size.toLong() > limits.max_pages) return call.fail(Error.Failed("At most ${limits.max_pages} pages"))
        val clean = cleanName(name) ?: return call.fail(Error.Failed("The file name isn't valid"))
        if (limits.max_pages < 1L || limits.max_side < 1L) return call.fail(Error.Failed("The limits aren't valid"))
        if (limits.cache < 4096L || limits.reserve < 0L) return call.fail(Error.Full) // fixed: minimum disk block charge
        if (page_size != null) {
            if (page_size.width <= 0L || page_size.height <= 0L) return call.fail(Error.Failed("The page size must be positive"))
            if (page_size.width > limits.max_side || page_size.height > limits.max_side) {
                return call.fail(Error.Failed("The page size is too large"))
            }
        }
        val context = app.context.applicationContext
        call.work {
            try {
                val chosen = page_size
                val sources = ArrayList<PdfPage>(pages.size)
                for (image in pages) {
                    val source = resolve(context, image) ?: return@work call.fail(Error.Failed("A page image can't be read"))
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    decode(context, source, bounds)
                    val width = bounds.outWidth
                    val height = bounds.outHeight
                    if (width <= 0 || height <= 0) return@work call.fail(Error.Failed("A page image can't be read"))
                    if (width.toLong() > limits.max_side || height.toLong() > limits.max_side) {
                        return@work call.fail(Error.Failed("A page image is too large"))
                    }
                    sources.add(PdfPage(source, width, height))
                }
                val root = PdfShelf.prepare(context, limits.cache, limits.reserve)
                val temp = PdfShelf.temp(root)
                var saved: File? = null
                try {
                    val document = PdfDocument()
                    try {
                        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
                        for ((at, page) in sources.withIndex()) {
                            val width = chosen?.width?.toInt() ?: page.width
                            val height = chosen?.height?.toInt() ?: page.height
                            val bitmap = decode(context, page.source, BitmapFactory.Options())
                                ?: throw PdfProblem(Error.Failed("A page image can't be read"))
                            try {
                                val info = PdfDocument.PageInfo.Builder(width, height, at + 1).create()
                                val sheet = document.startPage(info)
                                val canvas = sheet.canvas
                                canvas.drawColor(Color.WHITE)
                                val scale = minOf(width.toFloat() / bitmap.width, height.toFloat() / bitmap.height)
                                val shown = bitmap.width * scale
                                val tall = bitmap.height * scale
                                val left = (width - shown) / 2f
                                val top = (height - tall) / 2f
                                canvas.drawBitmap(bitmap, null, RectF(left, top, left + shown, top + tall), paint)
                                document.finishPage(sheet)
                            } finally {
                                bitmap.recycle()
                            }
                        }
                        FileOutputStream(temp).use { out -> document.writeTo(out) }
                    } finally {
                        document.close()
                    }
                    if (!looksPdf(temp)) throw PdfProblem(Error.Failed("The document couldn't be written"))
                    saved = PdfShelf.commit(root, temp, limits.cache, limits.reserve)
                    val file = saved
                    call.done(PdfFile(clean, "application/pdf", file.length(), Image(file)))
                } catch (problem: PdfProblem) {
                    call.fail(problem.why)
                } catch (_: IOException) {
                    call.fail(Error.Full)
                } catch (_: OutOfMemoryError) {
                    call.fail(Error.Failed("The phone has no memory for the document"))
                } catch (_: Exception) {
                    call.fail(Error.Failed("The document couldn't be written"))
                } finally {
                    if (saved == null) temp.delete()
                }
            } catch (problem: PdfProblem) {
                call.fail(problem.why)
            } catch (_: Exception) {
                call.fail(Error.Full)
            }
        }
    }
}
