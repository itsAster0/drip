package drip.renderer

import android.annotation.TargetApi
import android.app.Activity
import android.graphics.Color
import android.os.Build
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsetsController
import android.view.WindowManager
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.nio.ByteBuffer

/**
 * Draws what the engine says, with Android's own views. The bytes are in docs/screen.md.
 *
 * These three are the whole border, so that a thin library can put an engine in Rust behind them:
 * - [present] and [measure] are called on the engine's thread, always the same one.
 * - [deliver] is called on the main thread and has to return at once. Its bytes are good until it does.
 *
 * [phones] makes the views of plugins, by name.
 */
class Renderer(
    private val activity: Activity,
    phones: Map<String, PhoneMaker> = emptyMap(),
    deliver: (ByteBuffer) -> Unit,
) {
    private val colours = Colours()
    private val texts = Texts(activity, colours)
    private val measuring = Measuring(texts)
    private val tree = Tree(texts, phones.keys)
    private val screen = Screen(activity, tree.window, texts, colours, phones, deliver, ::bars)

    /** The window, which is node 0. */
    val view: View get() = screen.root

    /**
     * Whether the language of the app goes from right to left, or null when it's the phone's own. An app can be in another language than the
     * phone, and lines have to begin where its texts do. On the main thread.
     */
    var mirrored: Boolean? by screen::mirrored

    /** Fills the activity's window, behind the bars and the keyboard too, and takes over its back. For `onCreate`. */
    fun open() {
        val window = activity.window
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        if (Build.VERSION.SDK_INT >= 30) {
            @Suppress("DEPRECATION") // Android 15 does this by itself.
            window.setDecorFitsSystemWindows(false)
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
        }
        // Android 15 does this by itself too.
        @Suppress("DEPRECATION")
        window.statusBarColor = Color.TRANSPARENT
        @Suppress("DEPRECATION")
        window.navigationBarColor = Color.TRANSPARENT
        activity.setContentView(view)
        // Android's own frames around it lose the wheel in the same way as `Group` says, on the right side of a wide window.
        window.decorView.setOnGenericMotionListener { _, event ->
            event.actionMasked == MotionEvent.ACTION_SCROLL && view.dispatchGenericMotionEvent(event)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            val back = if (Build.VERSION.SDK_INT >= 34) gesture() else OnBackInvokedCallback(::back)
            activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, back)
            forget = { activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(back) }
        }
    }

    /** From Android 14 on the page can follow the finger. A back without a finger only goes through. */
    @TargetApi(34)
    internal fun gesture() = object : OnBackAnimationCallback {
        override fun onBackStarted(event: BackEvent) = screen.back.begin(event.swipeEdge == BackEvent.EDGE_RIGHT)
        override fun onBackProgressed(event: BackEvent) = screen.back.go(event.progress)
        override fun onBackCancelled() = screen.back.giveUp()
        override fun onBackInvoked() = screen.back.goThrough()
    }

    /** Dark letters in Android's bars on a light page. */
    private fun bars(light: Boolean) {
        val window = activity.window
        if (Build.VERSION.SDK_INT >= 30) {
            val both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(if (light) both else 0, both)
            return
        }
        @Suppress("DEPRECATION")
        window.decorView.run {
            val both = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            systemUiVisibility = if (light) systemUiVisibility or both else systemUiVisibility and both.inv()
        }
    }

    private var forget = {}

    /**
     * Tells where each scroll is, and nothing after that. For another renderer of the same engine, which goes on from there. This one
     * gives Android's back away and shows no more changes.
     */
    fun close() {
        screen.close()
        forget()
        // The activity can stay, with a `FailedPage`.
        activity.window.decorView.setOnGenericMotionListener(null)
    }

    /** Android's back, for an activity on Android 12 and older, which gets it in `onBackPressed`. */
    fun back() = screen.events.back()

    /**
     * Shows a block of changes in one frame. The bytes may be used again when it returns.
     *
     * @throws BadBytes at the first mistake. What came before it is shown.
     */
    fun present(changes: ByteBuffer) {
        var mistake: BadBytes? = null
        val good = tree.read(changes) { mistake = it }
        if (good.isNotEmpty()) screen.come(good)
        mistake?.let { throw it }
    }

    /**
     * How large texts are. The answer is good until the next call.
     *
     * @throws BadBytes at the first mistake.
     */
    fun measure(questions: ByteBuffer): ByteBuffer = measuring.answer(questions)
}
