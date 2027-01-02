package drip.plugin

import android.content.Context
import android.net.ConnectivityManager
import android.net.http.HttpEngine
import android.net.http.NetworkException
import android.os.Build
import android.os.ext.SdkExtensions
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLException

/**
 * Opens an HTTP connection. When [useEngine] is `true` and the phone has Android's Chrome-based [HttpEngine]
 * (Android 14+, or Android 12+ with S extension 7), uses a shared process-wide engine; otherwise falls back to
 * [URL.openConnection].
 */
fun openHttp(context: Context, url: URL, useEngine: Boolean = false): HttpURLConnection {
    if (!useEngine || !hasHttpEngine()) return url.openConnection() as HttpURLConnection
    return ChromeEngine.open(context, url) ?: url.openConnection() as HttpURLConnection
}

/** Whether this phone exposes [HttpEngine] without loading API 30+ classes on older Android versions. */
internal fun hasHttpEngine(): Boolean =
    Build.VERSION.SDK_INT >= 34 || Build.VERSION.SDK_INT >= 31 && From31.hasHttpEngine()

private object From31 {
    fun hasHttpEngine(): Boolean = SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 7
}

/**
 * Holds the process-wide [HttpEngine] in a separate class so ART on Android 8–13 without S extension 7 never
 * resolves `android.net.http.*` types.
 */
private object ChromeEngine {
    private var cached: HttpEngine? = null
    private var tried = false

    @Synchronized
    private fun engine(context: Context): HttpEngine? {
        if (!tried) {
            tried = true
            cached = runCatching {
                HttpEngine.Builder(context.applicationContext)
                    .setEnableHttp2(true)
                    .setEnableQuic(true)
                    .setEnableBrotli(true)
                    .setEnableHttpCache(HttpEngine.Builder.HTTP_CACHE_DISABLED, 0)
                    .build()
            }.getOrNull()
        }
        return cached
    }

    fun open(context: Context, url: URL): HttpURLConnection? {
        val httpEngine = engine(context) ?: return null
        val inner = runCatching { httpEngine.openConnection(url) as HttpURLConnection }.getOrNull() ?: return null
        val network = context.applicationContext.getSystemService(ConnectivityManager::class.java)
        return FromEngine(url, inner, network)
    }

    private val timeouts: ScheduledExecutorService by lazy {
        ScheduledThreadPoolExecutor(1) { task ->
            Thread(task, "http-engine-timeout").apply { isDaemon = true }
        }.apply { removeOnCancelPolicy = true }
    }

    /**
     * Wraps [HttpEngine]'s [HttpURLConnection] so offline, TLS and timeout failures match Android's default client.
     * The engine only starts work once headers or streams are touched, so [connect] checks the active network and,
     * for requests without a body, waits for the response code here before callers mark the server as reached.
     */
    private class FromEngine(
        url: URL,
        private val inner: HttpURLConnection,
        private val network: ConnectivityManager?,
    ) : HttpURLConnection(url) {
        private var hasResponse = false

        override fun connect() {
            if (connected) return
            if (network != null && network.activeNetwork == null) throw UnknownHostException(url.host)
            if (inner.doOutput) {
                mapped { inner.connect() }
            } else {
                // Without a body the request can be sent right away so connect errors surface before `reached`.
                withTimeout(responseTimeout()) {
                    inner.connect()
                    inner.responseCode
                }
                hasResponse = true
            }
            connected = true
        }

        override fun disconnect() = inner.disconnect()
        override fun usingProxy() = inner.usingProxy()

        override fun setRequestMethod(method: String) = inner.setRequestMethod(method)
        override fun getRequestMethod(): String = inner.requestMethod
        override fun setRequestProperty(key: String, value: String?) = inner.setRequestProperty(key, value)
        override fun addRequestProperty(key: String, value: String?) = inner.addRequestProperty(key, value)
        override fun getRequestProperty(key: String?): String? = inner.getRequestProperty(key)
        override fun getRequestProperties(): Map<String, List<String>> = inner.requestProperties
        override fun setInstanceFollowRedirects(yes: Boolean) = inner.setInstanceFollowRedirects(yes)
        override fun getInstanceFollowRedirects() = inner.instanceFollowRedirects
        override fun setUseCaches(yes: Boolean) = inner.setUseCaches(yes)
        override fun getUseCaches() = inner.useCaches
        override fun setDoOutput(yes: Boolean) = inner.setDoOutput(yes)
        override fun getDoOutput() = inner.doOutput
        override fun setDoInput(yes: Boolean) = inner.setDoInput(yes)
        override fun getDoInput() = inner.doInput
        override fun setConnectTimeout(timeout: Int) = inner.setConnectTimeout(timeout)
        override fun getConnectTimeout() = inner.connectTimeout
        override fun setReadTimeout(timeout: Int) = inner.setReadTimeout(timeout)
        override fun getReadTimeout() = inner.readTimeout
        override fun setFixedLengthStreamingMode(length: Int) = inner.setFixedLengthStreamingMode(length)
        override fun setFixedLengthStreamingMode(length: Long) = inner.setFixedLengthStreamingMode(length)
        override fun setChunkedStreamingMode(length: Int) = inner.setChunkedStreamingMode(length)

        override fun getOutputStream(): OutputStream = mapped {
            val out = inner.outputStream
            object : OutputStream() {
                override fun write(b: Int) = mapped { out.write(b) }
                override fun write(b: ByteArray, off: Int, len: Int) = mapped { out.write(b, off, len) }
                override fun flush() = mapped { out.flush() }
                override fun close() = mapped { out.close() }
            }
        }

        override fun getInputStream(): InputStream {
            // Cronet stops a non-followed redirect before reading its body, so reading its stream throws.
            if (isUnfollowedRedirect()) return ByteArrayInputStream(ByteArray(0))
            return mapped { wrapInput(inner.inputStream) }
        }
        override fun getErrorStream(): InputStream? = inner.errorStream?.let(::wrapInput)
        override fun getResponseCode(): Int =
            if (hasResponse) mapped { inner.responseCode }
            else withTimeout(responseTimeout()) { inner.responseCode }.also { hasResponse = true }

        override fun getResponseMessage(): String? =
            if (hasResponse) mapped { inner.responseMessage }
            else withTimeout(responseTimeout()) { inner.responseMessage }.also { hasResponse = true }
        override fun getContentLength(): Int = inner.contentLength
        override fun getContentLengthLong(): Long = inner.contentLengthLong
        override fun getContentType(): String? = inner.contentType
        override fun getHeaderFields(): Map<String?, List<String>> = inner.headerFields
        override fun getHeaderField(name: String?): String? = inner.getHeaderField(name)
        override fun getHeaderField(at: Int): String? = inner.getHeaderField(at)
        override fun getHeaderFieldKey(at: Int): String? = inner.getHeaderFieldKey(at)

        private fun wrapInput(input: InputStream): InputStream = object : InputStream() {
            override fun read(): Int = withTimeout(inner.readTimeout) { input.read() }
            override fun read(b: ByteArray, off: Int, len: Int): Int = withTimeout(inner.readTimeout) { input.read(b, off, len) }
            override fun available(): Int = mapped { input.available() }
            override fun close() = mapped { input.close() }
        }

        private fun responseTimeout(): Int = if (inner.readTimeout > 0) inner.readTimeout else inner.connectTimeout

        private inline fun <T> withTimeout(ms: Int, block: () -> T): T {
            if (ms <= 0) return mapped(block)
            val timedOut = AtomicBoolean()
            val future = timeouts.schedule({
                timedOut.set(true)
                runCatching { inner.disconnect() }.let {}
            }, ms.toLong(), TimeUnit.MILLISECONDS)
            return try {
                mapped(block)
            } catch (error: IOException) {
                if (timedOut.get()) throw SocketTimeoutException("timed out").apply { initCause(error) }
                throw error
            } finally {
                future.cancel(false)
            }
        }

        private fun isUnfollowedRedirect(): Boolean =
            !inner.instanceFollowRedirects &&
                runCatching { inner.responseCode }.getOrDefault(0) in REDIRECT_CODES &&
                inner.getHeaderField("Location") != null

        private inline fun <T> mapped(block: () -> T): T = try {
            block()
        } catch (error: IOException) {
            throw translate(error, url.host)
        }
    }

    private fun translate(error: IOException, host: String): IOException {
        if (error is SocketTimeoutException || error is SSLException || error is UnknownHostException || error is ConnectException) {
            return error
        }
        generateSequence<Throwable>(error) { it.cause }.filterIsInstance<SSLException>().firstOrNull()?.let { return it }
        val net = generateSequence<Throwable>(error) { it.cause }.filterIsInstance<NetworkException>().firstOrNull()
        if (net != null) {
            val message = net.message ?: error.message ?: ""
            if (isTlsError(message)) return SSLException(message, error)
            return when (net.errorCode) {
                NetworkException.ERROR_TIMED_OUT,
                NetworkException.ERROR_CONNECTION_TIMED_OUT -> SocketTimeoutException(message).apply { initCause(error) }
                NetworkException.ERROR_HOSTNAME_NOT_RESOLVED,
                NetworkException.ERROR_INTERNET_DISCONNECTED -> UnknownHostException(host).apply { initCause(error) }
                NetworkException.ERROR_CONNECTION_REFUSED,
                NetworkException.ERROR_ADDRESS_UNREACHABLE -> ConnectException(message).apply { initCause(error) }
                else -> error
            }
        }
        val message = error.message ?: ""
        if (isTlsError(message)) return SSLException(message, error)
        return error
    }

    private val REDIRECT_CODES = setOf(301, 302, 303, 307, 308)

    private fun isTlsError(message: String): Boolean =
        "ERR_CERT_" in message || "ERR_SSL_" in message || "ERR_TLS_" in message || "ERR_BAD_SSL_" in message
}
