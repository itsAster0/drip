@file:Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")

package drip.plugin

import android.app.Fragment
import android.content.Intent
import android.os.Bundle

/** One platform fragment per request. Android routes replies by fragment, including late replies after cancellation. */
class ActivityReply : Fragment() {
    internal var receive: ((Int, Intent?) -> Unit)? = null

    internal var lost: (() -> Unit)? = null

    override fun onDestroy() {
        val unanswered = lost
        receive = null
        lost = null
        super.onDestroy()
        unanswered?.invoke()
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        // Android restored a task after process death. Its engine and caller are gone.
        if (receive == null) forget()
    }

    internal fun forget() {
        lost = null
        receive = null
        fragmentManager?.beginTransaction()?.remove(this)?.commitAllowingStateLoss()
    }

    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        val run = receive
        forget()
        run?.invoke(result, data)
    }
}
