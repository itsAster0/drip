package drip.demo

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import java.io.FileNotFoundException

/** A provider of the demo app under an authority that doesn't begin with the package name, for a share test. */
class OwnFeed : ContentProvider() {
    override fun onCreate() = true

    override fun getType(uri: Uri): String? = "application/pdf"

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor = throw FileNotFoundException()

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?): Cursor? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException()

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?): Int = throw UnsupportedOperationException()

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?): Int = throw UnsupportedOperationException()
}
