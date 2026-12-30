package drip.renderer

import android.annotation.TargetApi
import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.ImageDecoder
import android.graphics.Picture
import android.graphics.RenderEffect
import android.graphics.RenderNode
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.graphics.Typeface
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.StaticLayout
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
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

    private class TooLarge : RuntimeException()

    fun decode(data: ByteArray, soft: Boolean, sample: (width: Int, height: Int) -> Int): Decoded? {
        var width = 0
        var height = 0
        val bitmap = try {
            ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
                width = info.size.width
                height = info.size.height
                if (!Pictures.fitsPixels(width, height)) throw TooLarge()
                decoder.setTargetSampleSize(sample(width, height))
                if (soft) decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
        } catch (_: TooLarge) {
            return null
        }
        return Decoded(bitmap, width, height)
    }

    fun heading(view: View, yes: Boolean) {
        view.isAccessibilityHeading = yes
    }

    fun pane(view: View, title: CharSequence?) {
        view.accessibilityPaneTitle = title
    }

    fun hardwareBitmap(picture: Picture, width: Int, height: Int): Bitmap =
        Bitmap.createBitmap(picture, width, height, Bitmap.Config.HARDWARE)

    const val SHORT_EDGES_CUTOUT: Int = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES

    fun cutout(window: Window): Int = window.attributes.layoutInDisplayCutoutMode

    fun setCutout(window: Window, mode: Int) {
        window.attributes = window.attributes.apply { layoutInDisplayCutoutMode = mode }
    }
}

@TargetApi(29)
internal object From29 {
    @Suppress("DEPRECATION")
    fun statusContrast(window: Window): Boolean = window.isStatusBarContrastEnforced

    fun navigationContrast(window: Window): Boolean = window.isNavigationBarContrastEnforced

    @Suppress("DEPRECATION")
    fun barContrast(window: Window, status: Boolean, navigation: Boolean) {
        window.isStatusBarContrastEnforced = status
        window.isNavigationBarContrastEnforced = navigation
    }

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
    const val ALWAYS_CUTOUT: Int = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS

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

    fun watchKeyboard(view: View, moves: KeyboardMoves) {
        view.setWindowInsetsAnimationCallback(KeyboardAnimation(moves))
    }

    fun unwatchKeyboard(view: View) {
        view.setWindowInsetsAnimationCallback(null)
    }

    private class KeyboardAnimation(private val moves: KeyboardMoves) :
        WindowInsetsAnimation.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
        private fun isKeyboard(animation: WindowInsetsAnimation) =
            animation.typeMask and WindowInsets.Type.ime() != 0

        override fun onPrepare(animation: WindowInsetsAnimation) {
            if (isKeyboard(animation)) moves.prepare()
        }

        override fun onStart(
            animation: WindowInsetsAnimation,
            bounds: WindowInsetsAnimation.Bounds,
        ): WindowInsetsAnimation.Bounds {
            if (isKeyboard(animation)) moves.start()
            return bounds
        }

        override fun onProgress(
            insets: WindowInsets,
            runningAnimations: MutableList<WindowInsetsAnimation>,
        ): WindowInsets {
            var found: WindowInsetsAnimation? = null
            for (i in runningAnimations.indices) {
                val item = runningAnimations[i]
                if (isKeyboard(item)) {
                    found = item
                    break
                }
            }
            if (found != null) {
                moves.progress(keyboard(insets), edges(insets).bottom, found.interpolatedFraction)
            }
            return insets
        }

        override fun onEnd(animation: WindowInsetsAnimation) {
            if (isKeyboard(animation)) moves.end()
        }
    }
}

@TargetApi(31)
internal object From31 {
    fun distance(edge: EdgeEffect) = edge.distance
    fun pull(edge: EdgeEffect, part: Float, side: Float) = edge.onPullDistance(part, side)

    fun blurEffect(radius: Float): Any =
        RenderEffect.createBlurEffect(radius, radius, Shader.TileMode.CLAMP)

    fun colorEffect(table: FloatArray): Any =
        RenderEffect.createColorFilterEffect(ColorMatrixColorFilter(ColorMatrix(table)))

    fun chainEffect(outer: Any, inner: Any): Any =
        RenderEffect.createChainEffect(outer as RenderEffect, inner as RenderEffect)

    fun setRenderEffect(view: View, effect: Any?) {
        view.setRenderEffect(effect as? RenderEffect)
    }

    fun effectNode(): Any = RenderNode("effects")

    fun setNodeEffect(node: Any, effect: Any?) {
        (node as RenderNode).setRenderEffect(effect as? RenderEffect)
    }

    fun drawNodeEffect(node: Any, canvas: Canvas, width: Int, height: Int, draw: (Canvas) -> Unit) {
        val renderNode = node as RenderNode
        renderNode.setPosition(0, 0, width, height)
        val recording = renderNode.beginRecording()
        try {
            draw(recording)
        } finally {
            renderNode.endRecording()
        }
        canvas.drawRenderNode(renderNode)
    }

    fun clearNodeEffect(node: Any) {
        val renderNode = node as RenderNode
        renderNode.setRenderEffect(null)
        renderNode.discardDisplayList()
    }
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

    @Volatile
    var shadersInitialized = false
        private set

    /** Isolated nested object so apps without shaders never initialize `RuntimeShader`. */
    @TargetApi(33)
    object Shaders {
        init {
            shadersInitialized = true
        }

        private val UNIFORM_NAMES = Array(32) { "_u$it" }

        fun compile(agsl: String): Shader = RuntimeShader(agsl)

        fun runtimeEffect(shader: Shader): Any =
            RenderEffect.createRuntimeShaderEffect(shader as RuntimeShader, "_in")

        fun bind(
            program: Shader,
            fill: ShaderFill,
            orgX: Float,
            orgY: Float,
            width: Float,
            height: Float,
            unit: Float,
            rtl: Boolean,
            colours: Colours,
            tracks: ShaderTracks?,
            back: BackGesture,
        ): Shader? {
            val shader = program as? RuntimeShader ?: return null
            return try {
                shader.setFloatUniform("_sz", width, height)
                shader.setFloatUniform("_org", orgX, orgY)
                shader.setFloatUniform("_unit", unit)
                shader.setFloatUniform("_rtl", if (rtl) 1f else 0f)
                val uniforms = fill.uniforms
                for (i in uniforms.indices) {
                    val name = if (i < UNIFORM_NAMES.size) UNIFORM_NAMES[i] else "_u$i"
                    when (val u = uniforms[i]) {
                        is ShaderUniform.FloatVal -> shader.setFloatUniform(name, u.value)
                        is ShaderUniform.IntVal -> shader.setIntUniform(name, u.value)
                        is ShaderUniform.ColorVal -> {
                            val argb = colours.of(u.colour)
                            shader.setFloatUniform(
                                name,
                                ((argb ushr 16) and 0xFF) / 255f,
                                ((argb ushr 8) and 0xFF) / 255f,
                                (argb and 0xFF) / 255f,
                                ((argb ushr 24) and 0xFF) / 255f,
                            )
                        }
                        is ShaderUniform.TrackVal -> {
                            val v = tracks?.valueOf(u.track, back) ?: u.track.still
                            shader.setFloatUniform(name, v)
                        }
                    }
                }
                shader
            } catch (_: Throwable) {
                null
            }
        }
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
