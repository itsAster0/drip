package plugin.feel_android

import android.os.Build
import android.view.HapticFeedbackConstants as Haptic
import drip.plugin.App
import plugin.feel.Feel

class FeelAnswer(private val app: App) : Feel {
    override fun select() = play(Haptic.CLOCK_TICK)
    override fun confirm() = play(if (Build.VERSION.SDK_INT >= 30) Haptic.CONFIRM else Haptic.LONG_PRESS)
    override fun reject() = play(if (Build.VERSION.SDK_INT >= 30) Haptic.REJECT else Haptic.LONG_PRESS)

    private fun play(kind: Int) {
        val screen = app.activity ?: return
        app.main {
            if (screen === app.activity && screen.hasWindowFocus()) {
                (screen.currentFocus ?: screen.window.decorView).performHapticFeedback(kind)
            }
        }
    }
}
