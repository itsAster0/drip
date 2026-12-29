package drip.test

import android.app.NotificationManager
import android.media.AudioManager
import drip.plugin.App
import plugin.sounds.Limits
import plugin.sounds_android.SoundsAnswer

val soundTests: List<Pair<String, World.() -> Unit>> = listOf(
    "sounds plays a loaded cue only while visible and allowed" to {
        val app = App(activity.applicationContext)
        val sounds = SoundsAnswer(app)
        val audio = activity.getSystemService(AudioManager::class.java)
        val notifications = activity.getSystemService(NotificationManager::class.java)
        val mode = audio.ringerMode
        val access = notifications.isNotificationPolicyAccessGranted
        val effects = shell("settings get system sound_effects_enabled")
        fun ring(value: Int) {
            audio.ringerMode = value
            until("ringer mode $value") { audio.ringerMode == value }
        }
        try {
            if (!access) shell("cmd notification allow_dnd drip.demo")
            shell("settings put system sound_effects_enabled 1")
            ring(AudioManager.RINGER_MODE_NORMAL)
            until("window focus") { activity.hasWindowFocus() }
            main {
                sounds.setup(Limits(4, 250, 12, 524288, 3145728, 3000, 384000, 32, 4194304))
                app.activity = activity
                app.visibility(true)
                same(0, sounds.playNow("tick"), "cold")
            }
            // It plays by itself once it's loaded. A busy phone can need longer than it may be late.
            check((1..5).any {
                main {
                    app.visibility(false)
                    app.visibility(true)
                    sounds.playNow("tick")
                }
                Thread.sleep(400)
                main { sounds.voices.isNotEmpty() }
            }) { "the cold cue never played" }
            until("a SoundPool stream") { sounds.playNow("tick") > 0 }
            main {
                same(0, sounds.playNow("missing"))
                same(0, sounds.playNow("broken"))
            }
            ring(AudioManager.RINGER_MODE_SILENT)
            main { same(0, sounds.playNow("tick"), "silent") }
            ring(AudioManager.RINGER_MODE_NORMAL)
            main {
                check(sounds.playNow("tick") > 0) { "no stream after unmuting" }
                app.visibility(false)
                same(0, sounds.playNow("tick"), "hidden")
            }
        } finally {
            main { app.visibility(false) }
            audio.ringerMode = mode
            if (!access) shell("cmd notification disallow_dnd drip.demo")
            if (effects == "null") shell("settings delete system sound_effects_enabled")
            else shell("settings put system sound_effects_enabled $effects")
        }
    },
)
