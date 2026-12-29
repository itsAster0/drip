@file:Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")

package plugin.os

import android.graphics.Bitmap
import android.net.http.SslError
import android.os.Message
import android.webkit.ConsoleMessage
import android.webkit.JsResult
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebMessage
import android.webkit.WebMessagePort
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient

/** Android makes an interface from a script, but not a class. These pass on what Android calls. */
internal object Extended {
    val all: Map<String, (Listening) -> Any> = mapOf(
        "android.webkit.WebViewClient" to ::Client,
        "android.webkit.WebChromeClient" to ::Chrome,
        "android.webkit.WebMessagePort\$WebMessageCallback" to ::Messages,
    )
}

private const val VIEW = "android.webkit.WebView"
private const val REQUEST = "android.webkit.WebResourceRequest"
private val nothing: Class<*> = Void.TYPE
private val yes: Class<*> = Boolean::class.java

private class Client(private val to: Listening) : WebViewClient() {
    override fun onPageStarted(view: WebView, url: String?, icon: Bitmap?) {
        to.called("onPageStarted($VIEW,java.lang.String,android.graphics.Bitmap)", arrayOf(view, url, icon), nothing) { super.onPageStarted(view, url, icon) }
    }

    override fun onPageFinished(view: WebView, url: String?) {
        to.called("onPageFinished($VIEW,java.lang.String)", arrayOf(view, url), nothing) { super.onPageFinished(view, url) }
    }

    override fun onPageCommitVisible(view: WebView, url: String?) {
        to.called("onPageCommitVisible($VIEW,java.lang.String)", arrayOf(view, url), nothing) { super.onPageCommitVisible(view, url) }
    }

    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
        to.called("shouldOverrideUrlLoading($VIEW,$REQUEST)", arrayOf(view, request), yes) { super.shouldOverrideUrlLoading(view, request) } as Boolean

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
        to.called("shouldInterceptRequest($VIEW,$REQUEST)", arrayOf(view, request), WebResourceResponse::class.java) { super.shouldInterceptRequest(view, request) } as WebResourceResponse?

    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
        to.called("onReceivedError($VIEW,$REQUEST,android.webkit.WebResourceError)", arrayOf(view, request, error), nothing) { super.onReceivedError(view, request, error) }
    }

    override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
        to.called("onReceivedHttpError($VIEW,$REQUEST,android.webkit.WebResourceResponse)", arrayOf(view, request, response), nothing) { super.onReceivedHttpError(view, request, response) }
    }

    override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
        to.called("onReceivedSslError($VIEW,android.webkit.SslErrorHandler,android.net.http.SslError)", arrayOf(view, handler, error), nothing) { super.onReceivedSslError(view, handler, error) }
    }

    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean =
        to.called("onRenderProcessGone($VIEW,android.webkit.RenderProcessGoneDetail)", arrayOf(view, detail), yes) { super.onRenderProcessGone(view, detail) } as Boolean
}

private class Chrome(private val to: Listening) : WebChromeClient() {
    override fun onProgressChanged(view: WebView, percent: Int) {
        to.called("onProgressChanged($VIEW,int)", arrayOf(view, percent), nothing) { super.onProgressChanged(view, percent) }
    }

    override fun onReceivedTitle(view: WebView, title: String?) {
        to.called("onReceivedTitle($VIEW,java.lang.String)", arrayOf(view, title), nothing) { super.onReceivedTitle(view, title) }
    }

    override fun onConsoleMessage(message: ConsoleMessage): Boolean =
        to.called("onConsoleMessage(android.webkit.ConsoleMessage)", arrayOf(message), yes) { super.onConsoleMessage(message) } as Boolean

    override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult): Boolean =
        to.called("onJsAlert($VIEW,java.lang.String,java.lang.String,android.webkit.JsResult)", arrayOf(view, url, message, result), yes) { super.onJsAlert(view, url, message, result) } as Boolean

    override fun onCreateWindow(view: WebView, dialog: Boolean, gesture: Boolean, result: Message): Boolean =
        to.called("onCreateWindow($VIEW,boolean,boolean,android.os.Message)", arrayOf(view, dialog, gesture, result), yes) { super.onCreateWindow(view, dialog, gesture, result) } as Boolean

    override fun onShowFileChooser(view: WebView, files: ValueCallback<Array<android.net.Uri>>, asks: FileChooserParams): Boolean =
        to.called("onShowFileChooser($VIEW,android.webkit.ValueCallback,android.webkit.WebChromeClient\$FileChooserParams)", arrayOf(view, files, asks), yes) { super.onShowFileChooser(view, files, asks) } as Boolean
}

private class Messages(private val to: Listening) : WebMessagePort.WebMessageCallback() {
    override fun onMessage(port: WebMessagePort, message: WebMessage) {
        to.called("onMessage(android.webkit.WebMessagePort,android.webkit.WebMessage)", arrayOf(port, message), nothing) { super.onMessage(port, message) }
    }
}
