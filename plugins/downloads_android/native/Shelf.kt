package plugin.downloads_android

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import plugin.downloads.State

/** Gives another app the one file that the user opened there, to read and nothing else. Android lets no other in. */
internal class Shelf : ContentProvider() {
    override fun onCreate() = true

    private fun find(uri: Uri): Pair<Load, File>? {
        val loads = Loads.of(context ?: return null)
        val load = uri.pathSegments.firstOrNull()?.toIntOrNull()?.let(loads::find)
            ?.takeIf { it.state == State.Done && !loads.places.isGone(it) } ?: return null
        return loads.places.file(load)?.let { load to it }
    }

    override fun getType(uri: Uri) = find(uri)?.first?.type

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val file = find(uri)?.second
        if (file == null || mode != "r") throw FileNotFoundException()
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?): Cursor {
        val names = (projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE))
        val rows = MatrixCursor(names)
        val file = find(uri)?.second ?: return rows
        rows.addRow(names.map { if (it == OpenableColumns.DISPLAY_NAME) file.name else if (it == OpenableColumns.SIZE) file.length() else null })
        return rows
    }

    override fun insert(uri: Uri, values: ContentValues?) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = throw UnsupportedOperationException()
}
