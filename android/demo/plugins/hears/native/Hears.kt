package plugin.hears

import drip.plugin.App
import java.util.concurrent.CopyOnWriteArrayList
import plugin.language.Bugs
import plugin.language.Log

/** All that was heard since the process began. */
object Heard {
    val all = CopyOnWriteArrayList<String>()
}

class BugsAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Bugs {
    init {
        Heard.all += "ready"
    }

    override fun found(bug: String, release: String) {
        Heard.all += "bug $bug in \"$release\""
    }
}

class LogAnswer(@Suppress("UNUSED_PARAMETER") app: App) : Log {
    override fun said(message: String) {
        Heard.all += "said $message"
    }

    override fun took(name: String, time: Long) {
        Heard.all += "$name took ${time in 0..5000}"
    }
}
