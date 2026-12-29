@file:Suppress("DEPRECATION")

package plugin.unlock_android

import android.app.Activity
import android.app.Application
import android.app.KeyguardManager
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import plugin.unlock.Unlock

class UnlockAnswer(private val app: App) : Unlock {
    private val lock get() = app.context.getSystemService(KeyguardManager::class.java)
    private var pending: Request? = null

    override fun ready(call: Tries<Boolean>) = call.main { call.done(lock.isDeviceSecure) }

    override fun ask(call: Tries<Boolean?>, reason: String, wait: Long) = call.main {
        // fixed: it's the title of Android's own window, which has no room for more
        if (reason.length !in 1..200 || reason.isBlank() || reason.any { it.isISOControl() }) {
            return@main call.fail(Error.Failed("Give a short reason on one line"))
        }
        if (!lock.isDeviceSecure) return@main call.done(null)
        val screen = app.activity
        if (screen == null || screen.isFinishing || screen.isDestroyed || pending != null) return@main call.done(false)
        Request(screen, call, reason, wait).start()
    }

    // All transitions run on the main thread. A late callback belongs to its original request only.
    private inner class Request(
        val screen: Activity,
        val call: Tries<Boolean?>,
        val reason: String,
        val wait: Long,
    ) : Application.ActivityLifecycleCallbacks {
        val signal = CancellationSignal()
        val handler = Handler(Looper.getMainLooper())
        val began = SystemClock.elapsedRealtime()
        val focus = Runnable { beginWhenFocused() }
        @Volatile var cancelled = false
        var credential = false

        fun start() {
            pending = this
            screen.application.registerActivityLifecycleCallbacks(this)
            handler.postDelayed({ finish(false) }, wait)
            call.onCancel {
                cancelled = true
                app.main { finish(false) }
            }
            beginWhenFocused()
        }

        // App.active comes from onStart, before the returning window has focus.
        fun beginWhenFocused() {
            if (cancelled || screen !== app.activity) return finish(false)
            if (!screen.hasWindowFocus()) {
                // fixed: a window that comes back has the focus after a moment, or never
                if (SystemClock.elapsedRealtime() - began >= 1500) return finish(false)
                handler.postDelayed(focus, 50) // fixed: as above
                return
            }
            if (Build.VERSION.SDK_INT < 28) return pin()
            try {
                prompt()
            } catch (_: Exception) {
                pin()
            }
        }

        fun finish(yes: Boolean) {
            if (pending !== this) return
            pending = null
            handler.removeCallbacksAndMessages(null)
            screen.application.unregisterActivityLifecycleCallbacks(this)
            val confirmed = try {
                signal.cancel()
                yes && !cancelled && SystemClock.elapsedRealtime() - began < wait &&
                    app.activity === screen && !screen.isFinishing && !screen.isDestroyed &&
                    !screen.isChangingConfigurations && lock.isDeviceSecure && !lock.isDeviceLocked
            } catch (_: Exception) {
                false
            }
            call.done(confirmed)
        }

        fun pin() {
            if (pending !== this || credential) return
            credential = true
            try {
                signal.cancel()
                launchPin()
            } catch (_: Exception) {
                finish(false)
            }
        }

        fun launchPin() {
            val intent = lock.createConfirmDeviceCredentialIntent(reason, null) ?: return finish(false)
            // Only a system activity may vouch for the user. Ignore all returned data.
            val target = screen.packageManager.resolveActivity(intent, PackageManager.MATCH_SYSTEM_ONLY)
                ?.activityInfo ?: return finish(false)
            intent.setClassName(target.packageName, target.name)
            call.launch(intent) { status, _ -> finish(status == Activity.RESULT_OK) }
        }

        fun prompt() {
            val builder = BiometricPrompt.Builder(screen).setTitle(reason)
            when {
                Build.VERSION.SDK_INT >= 30 -> builder.setAllowedAuthenticators(
                    Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL
                )
                // On Android 10 `setDeviceCredentialAllowed` opens another activity, which would look like leaving the app.
                else -> builder.setNegativeButton("Use screen lock", screen.mainExecutor) { _, _ -> pin() }
            }
            builder.build().authenticate(signal, screen.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    if (!credential) finish(true)
                }

                override fun onAuthenticationError(code: Int, message: CharSequence) {
                    if (credential) return
                    when (code) {
                        BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT,
                        BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE,
                        BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS,
                        BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT,
                        BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT -> pin()
                        else -> finish(false)
                    }
                }
            })
        }

        override fun onActivityPaused(activity: Activity) {
            // The separate credential activity itself pauses us.
            if (activity === screen && !credential) finish(false)
        }

        override fun onActivityDestroyed(activity: Activity) {
            if (activity === screen) finish(false)
        }

        override fun onActivityCreated(activity: Activity, state: Bundle?) {}
        override fun onActivityStarted(activity: Activity) {}
        override fun onActivityResumed(activity: Activity) {}
        override fun onActivityStopped(activity: Activity) {}
        override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) {}
    }
}
