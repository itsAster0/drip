package drip.plugin

import drip.engine.Vault
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer

/**
 * Seals what a plugin has to keep in a file although it's private, such as what signs in again after the phone was off. The key is in [key],
 * and only this phone can open it. Give each plugin a file of its own, in `noBackupFilesDir`: elsewhere it's in backups and can't be opened.
 *
 * Both functions take some milliseconds, so call them on a thread for slow work. They throw an [IOException] when it doesn't work now and may
 * work later, and an [IllegalStateException] when nothing can ever open it again.
 */
class Sealed(key: File) {
    private val vault = Vault(key)

    @Synchronized
    fun seal(value: ByteArray): ByteArray {
        val sealed = vault.seal(ByteBuffer.wrap(value)) ?: throw IOException("the phone can't seal it now")
        return ByteArray(sealed.remaining()).also(sealed::get)
    }

    @Synchronized
    fun open(sealed: ByteArray): ByteArray {
        val opened = vault.open(ByteBuffer.wrap(sealed)) ?: throw IOException("the phone can't open it now")
        val value = ByteArray(opened.remaining() - 1).also(opened::get)
        check(opened.get() == 1.toByte()) { "nothing can open it again" }
        return value
    }
}
