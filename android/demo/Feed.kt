package drip.demo

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import kotlin.concurrent.thread

/** Another app's provider for share tests: a good image, a PDF, a huge file, a broken pipe and a pipe that never ends. */
class Feed : ContentProvider() {
    override fun onCreate() = true

    private fun name(uri: Uri): String? = when (uri.pathSegments.singleOrNull()) {
        "image" -> "photo.png"
        "good" -> "feed.pdf"
        "big" -> "big.pdf"
        "broken" -> "broken.pdf"
        "endless" -> "endless.pdf"
        else -> null
    }

    override fun getType(uri: Uri): String? = when (uri.pathSegments.singleOrNull()) {
        "image" -> "image/png"
        "good", "big", "broken", "endless" -> "application/pdf"
        else -> null
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException()
        val context = context ?: throw FileNotFoundException()
        return when (uri.pathSegments.singleOrNull()) {
            "image" -> ParcelFileDescriptor.open(bytes(context, "feed-image", PNG), ParcelFileDescriptor.MODE_READ_ONLY)
            "good" -> ParcelFileDescriptor.open(bytes(context, "feed-good", "hello file".toByteArray()), ParcelFileDescriptor.MODE_READ_ONLY)
            "big" -> ParcelFileDescriptor.open(bytes(context, "feed-big", ByteArray(2 * 1024 * 1024)), ParcelFileDescriptor.MODE_READ_ONLY)
            "broken" -> {
                val pair = ParcelFileDescriptor.createReliablePipe()
                val write = pair[1]
                thread(isDaemon = true) {
                    try {
                        val out = ParcelFileDescriptor.AutoCloseOutputStream(write)
                        out.write(ByteArray(100_000))
                        out.flush()
                        write.closeWithError("broken")
                    } catch (_: Exception) {
                    }
                }
                pair[0]
            }
            "endless" -> {
                val pair = ParcelFileDescriptor.createReliablePipe()
                val write = pair[1]
                thread(isDaemon = true) {
                    try {
                        ParcelFileDescriptor.AutoCloseOutputStream(write).use { out ->
                            val block = ByteArray(64 * 1024)
                            while (true) out.write(block)
                        }
                    } catch (_: Exception) {
                    }
                }
                pair[0]
            }
            else -> throw FileNotFoundException()
        }
    }

    private fun bytes(context: android.content.Context, name: String, data: ByteArray): File {
        val file = File(context.cacheDir, name)
        file.writeBytes(data)
        return file
    }

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?): Cursor {
        val names = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val rows = MatrixCursor(names)
        val name = name(uri) ?: return rows
        val context = context ?: return rows
        val size = when (uri.pathSegments.singleOrNull()) {
            "image" -> PNG.size.toLong()
            "good" -> 10L
            "big" -> 2L * 1024 * 1024
            else -> null
        }
        rows.addRow(names.map {
            when (it) {
                OpenableColumns.DISPLAY_NAME -> name
                OpenableColumns.SIZE -> size
                else -> null
            }
        })
        return rows
    }

    override fun insert(uri: Uri, values: ContentValues?) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()

    private companion object {
        // A 1x1 PNG, the same bytes as the shipped test picture.
        val PNG = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90.toByte(), 0x77, 0x53, 0xDE.toByte(), 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C.toByte(), 0x63, 0xF8.toByte(), 0xCF.toByte(), 0xC0.toByte(), 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xC9.toByte(), 0xFE.toByte(), 0x92.toByte(), 0xEF.toByte(), 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE.toByte(), 0x42, 0x60, 0x82.toByte())
    }
}
