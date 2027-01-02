package plugin.audio_android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.view.KeyEvent

/** A headset or Bluetooth button after Android has ended the app. A saved file begins again, when the app kept it. */
internal class MediaButtonReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MEDIA_BUTTON) return
        @Suppress("DEPRECATION")
        val event = intent.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT) ?: return
        if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount != 0) return
        when (event.keyCode) {
            KeyEvent.KEYCODE_MEDIA_PLAY -> play(context)
            KeyEvent.KEYCODE_MEDIA_PAUSE -> if (Player.item != null) Player.pause()
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK -> {
                if (Player.item == null) play(context)
                else if (Player.wanted) Player.pause()
                else Player.resume()
            }
            KeyEvent.KEYCODE_MEDIA_STOP -> if (Player.item != null) Player.stop() else LastTrack.forget(context)
        }
    }

    private fun play(context: Context) {
        if (Player.item == null) Player.restore(context) else Player.resume()
    }
}
