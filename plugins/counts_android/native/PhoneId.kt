// fixed values: salt and identifier widths for the private counts format
package plugin.counts_android

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.io.IOException
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.KeyGenerator
import javax.crypto.Mac
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec
import plugin.counts.Phones

internal class IdValue(val hex: String, val source: String)

/**
 * Derives the per-app phone id lazily on a background thread from an export-blocked Android Keystore
 * HMAC-SHA256 key and a 32-byte device-bound salt in `noBackupFilesDir`. Falls back to HMAC with the
 * salt when Keystore is unavailable.
 */
internal class PhoneId(
    private val folder: File,
    private val alias: String = ALIAS,
    private val keystoreMac: ((ByteArray) -> ByteArray)? = null,
) {
    private val saltFile = File(folder, "salt")
    private val sourceFile = File(folder, "id_source")

    @Synchronized
    fun idFor(mode: Phones, app: String, day: String): IdValue? {
        val period = when (mode) {
            Phones.Off -> return null
            Phones.Month -> day.take(7)
            Phones.Always -> "always"
        }
        val salt = loadOrCreateSalt() ?: return null
        val savedSource = readSource()
        if (savedSource == "random") {
            val fallback = try {
                hmacSalt(salt, "$app\n$period".toByteArray(Charsets.UTF_8))
            } catch (_: Throwable) {
                return null
            }
            return if (fallback.size >= 16) IdValue(toHex16(fallback), "random") else null
        }
        val tail = "\n$app\n$period".toByteArray(Charsets.UTF_8)
        val input = ByteArray(salt.size + tail.size)
        System.arraycopy(salt, 0, input, 0, salt.size)
        System.arraycopy(tail, 0, input, salt.size, tail.size)
        val ks = try {
            keystoreMac?.invoke(input) ?: hmacKeystore(input)
        } catch (_: Throwable) {
            null
        }
        if (ks != null && ks.size >= 16) {
            if (savedSource != "keystore") writeSource("keystore")
            return IdValue(toHex16(ks), "keystore")
        }
        // Never fall back to `random` on a phone whose id came from Keystore: that would count it twice in the same month.
        if (savedSource == "keystore" || (savedSource == null && keystoreMac == null && hasKeystoreKey())) return null
        val fallback = try {
            hmacSalt(salt, "$app\n$period".toByteArray(Charsets.UTF_8))
        } catch (_: Throwable) {
            return null
        }
        if (fallback.size < 16) return null
        writeSource("random")
        return IdValue(toHex16(fallback), "random")
    }

    @Synchronized
    fun delete() {
        saltFile.delete()
        File(folder, "salt.new").delete()
        sourceFile.delete()
        File(folder, "id_source.new").delete()
        try {
            val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
            if (store.containsAlias(alias)) store.deleteEntry(alias)
        } catch (_: Throwable) {
        }
    }

    private fun readSource(): String? = try {
        if (sourceFile.isFile) sourceFile.readText(Charsets.UTF_8).trim().takeIf { it == "keystore" || it == "random" } else null
    } catch (_: Throwable) {
        null
    }

    private fun writeSource(value: String) {
        try {
            folder.mkdirs()
            val tmp = File(sourceFile.path + ".new")
            tmp.writeText(value, Charsets.UTF_8)
            if (!tmp.renameTo(sourceFile)) tmp.delete()
        } catch (_: Throwable) {
        }
    }

    internal fun hasSalt(): Boolean = saltFile.isFile

    internal fun hasKeystoreKey(): Boolean = try {
        KeyStore.getInstance(KEYSTORE).apply { load(null) }.containsAlias(alias)
    } catch (_: Exception) {
        false
    }

    private fun loadOrCreateSalt(): ByteArray? {
        try {
            if (saltFile.isFile) {
                val existing = saltFile.readBytes()
                if (existing.size == SALT_BYTES) return existing
            }
        } catch (_: IOException) {
            return null
        }
        return try {
            folder.mkdirs()
            val fresh = ByteArray(SALT_BYTES).also(random::nextBytes)
            val tmp = File(folder, "salt.new")
            tmp.writeBytes(fresh)
            if (!tmp.renameTo(saltFile)) {
                tmp.delete()
                return null
            }
            fresh
        } catch (_: IOException) {
            null
        }
    }

    private fun hmacKeystore(input: ByteArray): ByteArray {
        val key = keystoreKey()
        return Mac.getInstance(ALG).apply { init(key) }.doFinal(input)
    }

    private fun keystoreKey(): SecretKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        val existing = store.getKey(alias, null) as? SecretKey
        if (existing != null) return existing
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
            .setDigests(KeyProperties.DIGEST_SHA256)
            .build()
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, KEYSTORE)
        gen.init(spec)
        return gen.generateKey()
    }

    private fun hmacSalt(salt: ByteArray, input: ByteArray): ByteArray {
        val key = SecretKeySpec(salt, ALG)
        return Mac.getInstance(ALG).apply { init(key) }.doFinal(input)
    }

    companion object {
        const val ALIAS = "drip-counts-id"
        private const val KEYSTORE = "AndroidKeyStore"
        private const val ALG = "HmacSHA256"
        private const val SALT_BYTES = 32
        private val random = SecureRandom()
        private val HEX = "0123456789abcdef".toCharArray()

        private fun toHex16(bytes: ByteArray): String {
            val out = CharArray(32)
            for (i in 0 until 16) {
                val b = bytes[i].toInt() and 0xFF
                out[i * 2] = HEX[b ushr 4]
                out[i * 2 + 1] = HEX[b and 0x0F]
            }
            return String(out)
        }
    }
}
