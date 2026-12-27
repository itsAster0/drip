package drip.renderer

import android.annotation.TargetApi
import android.app.Activity
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.RenderNode
import android.graphics.Typeface
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.StaticLayout
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.InputConnection
import android.view.inputmethod.TextAttribute
import android.widget.EdgeEffect
import android.widget.TextView
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.nio.ByteBuffer

// What only newer Androids have. A phone can't compile a class ahead that names something it lacks. It checks the whole class again at every
// start, while the user waits for the first screen. So those that every app needs call the newer things in here, and ask for the version first.

@TargetApi(28)
internal object From28 {
    fun handler(): Handler = Handler.createAsync(Looper.getMainLooper())
    fun tallFonts(builder: StaticLayout.Builder) = builder.setUseLineSpacingFromFallbacks(true)
    fun face(family: Typeface, weight: Int, slanted: Boolean): Typeface = Typeface.create(family, weight, slanted)

    fun decode(data: ByteArray, sample: (width: Int, height: Int) -> Int): Decoded {
        var width = 0
        var height = 0
        val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
            width = info.size.width
            height = info.size.height
            decoder.setTargetSampleSize(sample(width, height))
        }
        return Decoded(bitmap, width, height)
    }

    fun heading(view: View, yes: Boolean) {
        view.isAccessibilityHeading = yes
    }

    fun pane(view: View, title: CharSequence?) {
        view.accessibilityPaneTitle = title
    }
}

@TargetApi(29)
internal object From29 {
    fun cursor(view: TextView, ink: Int) {
        view.textCursorDrawable = view.textCursorDrawable?.mutate()?.apply { setTint(ink) }
    }

    fun record(width: Int, height: Int, held: OldContent? = null, draw: (Canvas) -> Unit): OldContent {
        val node = RenderNode("shared")
        node.setPosition(0, 0, width, height)
        val canvas = node.beginRecording()
        try {
            draw(canvas)
        } catch (t: Throwable) {
            held?.release()
            throw t
        } finally {
            node.endRecording()
        }
        var frozen = false
        return object : OldContent {
            override val width = width
            override val height = height

            override fun draw(canvas: Canvas, alpha: Float) {
                if (!canvas.isHardwareAccelerated || !node.hasDisplayList()) return
                if (!frozen) node.alpha = alpha
                canvas.drawRenderNode(node)
            }

            override fun freeze() {
                frozen = true
            }

            override fun release() {
                node.discardDisplayList()
                held?.release()
            }
        }
    }
}

@TargetApi(30)
internal object From30 {
    fun fill(window: Window) {
        @Suppress("DEPRECATION") // Android 15 does this by itself.
        window.setDecorFitsSystemWindows(false)
    }

    fun edges(insets: WindowInsets) = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
    fun keyboard(insets: WindowInsets) = insets.getInsets(WindowInsets.Type.ime()).bottom

    fun state(view: View, says: CharSequence?) {
        view.stateDescription = says
    }

    fun bars(window: Window, light: Boolean) {
        val both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (light) both else 0, both)
    }

    fun displayShort(wm: WindowManager): Int = wm.maximumWindowMetrics.bounds.run { minOf(width(), height()) }
}

@TargetApi(31)
internal object From31 {
    fun distance(edge: EdgeEffect) = edge.distance
    fun pull(edge: EdgeEffect, part: Float, side: Float) = edge.onPullDistance(part, side)
}

@TargetApi(33)
internal object From33 {
    // What `InputConnectionWrapper` does with these.
    fun composes(field: InputConnection, text: CharSequence, cursor: Int, more: TextAttribute?) = field.setComposingText(text, cursor, more)
    fun commits(field: InputConnection, text: CharSequence, cursor: Int, more: TextAttribute?) = field.commitText(text, cursor, more)
    fun takesUp(field: InputConnection, start: Int, end: Int, more: TextAttribute?) = field.setComposingRegion(start, end, more)

    /** Gets Android's back, until the answer is called. */
    fun takeBack(activity: Activity, screen: Screen): () -> Unit {
        val back = if (Build.VERSION.SDK_INT >= 34) Gesture(screen.back) else OnBackInvokedCallback { screen.events.back() }
        activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, back)
        return { activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(back) }
    }
}

/** From Android 14 on the page can follow the finger. A back without a finger only goes through. */
@TargetApi(34)
internal class Gesture(private val back: BackGesture) : OnBackAnimationCallback {
    override fun onBackStarted(event: BackEvent) = back.begin(event.swipeEdge == BackEvent.EDGE_RIGHT)
    override fun onBackProgressed(event: BackEvent) = back.go(event.progress)
    override fun onBackCancelled() = back.giveUp()
    override fun onBackInvoked() = back.goThrough()
}

@TargetApi(35)
internal object From35 {
    fun hurry(view: View, speed: Float) {
        view.frameContentVelocity = speed
    }
}
