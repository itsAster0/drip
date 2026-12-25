package drip.engine

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import java.io.File
import java.nio.ByteBuffer
import java.security.KeyStore
import java.security.SecureRandom
import java.util.UUID
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Seals what is private in a `saved` before it goes into a file, with AES-GCM. The key for that is in [file], and only the
 * phone's Keystore can open it, by a key whose name is in [file] too. So each file has its own there. One call of the Keystore takes milliseconds, so it opens the key once and not every value.
 *
 * [old] is where the file was before, which was in backups. It comes along when there is no other.
 *
 * Both functions give null when it doesn't work now, and it may work later. They are called on one thread at a time.
 */
internal class Vault(private val file: File, private val old: File? = null) {
    private var key: SecretKey? = null

    fun seal(value: ByteBuffer): ByteBuffer? = tried {
        // The phone picks another start for each value.
        val cipher = Cipher.getInstance(AES).apply { init(Cipher.ENCRYPT_MODE, key ?: read() ?: make()) }
        val start = cipher.iv
        check(start.size == START) { "a start of ${start.size} bytes" }
        val sealed = ByteBuffer.allocateDirect(START + cipher.getOutputSize(value.remaining()))
        sealed.put(start)
        cipher.doFinal(value, sealed)
        sealed.apply { flip() }.slice()
    }

    /** Gives the value and a byte 1 after it, or only a byte 0 when nothing can ever open this again. */
    fun open(sealed: ByteBuffer): ByteBuffer? = tried {
        val known = key ?: read()
        if (known == null || sealed.remaining() < START + TAG / 8) return@tried gone()
        val start = ByteArray(START).also { sealed.get(it) }
        val cipher = Cipher.getInstance(AES).apply { init(Cipher.DECRYPT_MODE, known, GCMParameterSpec(TAG, start)) }
        val value = ByteBuffer.allocateDirect(cipher.getOutputSize(sealed.remaining()) + 1)
        try {
            cipher.doFinal(sealed, value)
        } catch (_: AEADBadTagException) {
            return@tried gone()
        }
        value.put(1)
        value.apply { flip() }.slice()
    }

    private fun gone(): ByteBuffer = ByteBuffer.allocateDirect(1)

    /** The Keystore of a phone can fail in many ways, and some makers add their own. None of them may end the app. */
    private fun tried(work: () -> ByteBuffer?): ByteBuffer? = try {
        work()
    } catch (_: Exception) {
        null
    }

    /** Null when there is no key that the phone can still open. Anything else that goes wrong may pass, so it isn't that. */
    private fun read(): SecretKey? {
        if (!file.exists() && old?.renameTo(file) != true) return null
        val bytes = file.readBytes()
        val start = bytes.size - START - SIZE - TAG / 8
        if (start < 0) return null
        // The first ones had no name in the file, and all of them this one.
        val name = if (start == 0) "drip" else bytes.decodeToString(0, start)
        val outer = keys().getKey(name, null) as SecretKey? ?: return null
        return try {
            val cipher = Cipher.getInstance(AES).apply { init(Cipher.DECRYPT_MODE, outer, GCMParameterSpec(TAG, bytes, start, START)) }
            SecretKeySpec(cipher.doFinal(bytes, start + START, SIZE + TAG / 8), "AES").also { key = it }
        } catch (_: AEADBadTagException) {
            null
        } catch (_: KeyPermanentlyInvalidatedException) {
            null
        }
    }

    /** What was sealed before can't be opened any more after this. */
    private fun make(): SecretKey {
        val name = "drip-${UUID.randomUUID()}"
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val outer = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
            init(
                KeyGenParameterSpec.Builder(name, purposes)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
            generateKey()
        }
        val bytes = ByteArray(SIZE).also(SecureRandom()::nextBytes)
        try {
            val cipher = Cipher.getInstance(AES).apply { init(Cipher.ENCRYPT_MODE, outer) }
            val new = File(file.path + ".new")
            new.outputStream().use {
                it.write(name.encodeToByteArray() + cipher.iv + cipher.doFinal(bytes))
                it.fd.sync()
            }
            check(new.renameTo(file)) { "the key can't be written" }
        } catch (error: Exception) {
            // The next value tries again, with another one.
            keys().deleteEntry(name)
            throw error
        }
        return SecretKeySpec(bytes, "AES").also { key = it }
    }

    private fun keys() = KeyStore.getInstance(STORE).apply { load(null) }

    private companion object {
        const val STORE = "AndroidKeyStore"
        const val AES = "AES/GCM/NoPadding"
        /** Bytes of the key and of the start, and bits of the tag at the end. */
        const val SIZE = 32
        const val START = 12
        const val TAG = 128
    }
}
