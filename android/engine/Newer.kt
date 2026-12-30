package drip.engine

import android.annotation.TargetApi
import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.icu.number.NumberFormatter
import android.icu.util.ULocale

// What only newer Androids have. Kept in its own object so Android 8–10 can compile `Updates` and `Languages` ahead of time.

@TargetApi(30)
internal object From30 {
    fun write(number: Int, locale: ULocale): String = NumberFormatter.withLocale(locale).format(number).toString()

    /**
     * Classifies how [pid] ended, only when Android's exit record belongs to a start at or before
     * [startedAt] (ms since epoch). Returns 0 (Unknown), 1 (Clean), or 2 (Crash).
     */
    fun exitReason(context: Context, pid: Int, startedAt: Long): Int {
        if (pid <= 0 || startedAt <= 0L) return 0
        return try {
            val manager = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return 0
            val info = manager.getHistoricalProcessExitReasons(context.packageName, pid, 1).firstOrNull() ?: return 0
            if (info.pid != pid || info.timestamp < startedAt) return 0
            when (info.reason) {
                ApplicationExitInfo.REASON_CRASH,
                ApplicationExitInfo.REASON_CRASH_NATIVE,
                ApplicationExitInfo.REASON_ANR,
                ApplicationExitInfo.REASON_INITIALIZATION_FAILURE,
                -> 2
                ApplicationExitInfo.REASON_UNKNOWN -> 0
                else -> 1
            }
        } catch (_: Exception) {
            0
        }
    }
}
