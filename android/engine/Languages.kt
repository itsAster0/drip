package drip.engine

import android.annotation.TargetApi
import android.app.LocaleConfig
import android.app.LocaleManager
import android.content.Context
import android.content.res.Resources
import android.icu.number.NumberFormatter
import android.icu.text.DateFormatSymbols
import android.icu.text.DecimalFormat
import android.icu.text.NumberFormat
import android.icu.util.Calendar
import android.icu.util.ULocale
import android.os.Build
import android.os.LocaleList
import android.text.TextUtils
import android.text.format.DateFormat
import android.view.View
import java.time.Instant
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import java.util.Locale

/**
 * What the phone knows about languages and its time zone, as docs/screen.md says under "The phone's language". Before Android 13 the phone
 * can't keep a language for one app, so then ([keeps]) it is kept here.
 */
internal class Languages(private val context: Context, private val keeps: Boolean = Build.VERSION.SDK_INT < 33) {
    private val kept = context.getSharedPreferences("drip", Context.MODE_PRIVATE)

    /**
     * Whether the app's language goes from right to left, when the phone's goes the other way, and otherwise null. Known from the last
     * start on, so that the first frame is right. It counts for one start only, because the next version may not ask any more.
     */
    @Volatile
    var mirrored: Boolean? = if (kept.contains(MIRRORED)) kept.getBoolean(MIRRORED, false) else null
        private set

    /** The language that the app is in, and the one that it was written in. */
    @Volatile
    private var spoken = "en" to "en"

    /** The active language of the app, for local update rules. */
    val current: String get() = spoken.first

    /** The note of a release in the user's language, or else in the app's main one. */
    fun note(notes: Map<String, String>): String {
        val (now, main) = spoken
        return notes[now] ?: notes[now.substringBefore('-')] ?: notes[main] ?: ""
    }

    init {
        if (mirrored != null) kept.edit().remove(MIRRORED).apply()
    }

    /** The answer when [effect] is one of these. */
    fun asked(effect: String, inputs: List<Any?>): List<Any>? = when (effect) {
        "Phone.language" -> {
            @Suppress("UNCHECKED_CAST")
            language(inputs[0] as String, inputs[1] as List<String>)
        }
        "Phone.zone" -> zone(ZoneId.systemDefault(), Instant.now())
        else -> null
    }

    private fun language(pick: String, of: List<String>): List<String> {
        if (of.isEmpty()) return emptyList()
        if (pick.isNotEmpty()) keep(pick)
        offer(of)
        val phone = if (Build.VERSION.SDK_INT >= 33) From33.phone(context) else Resources.getSystem().configuration.locales
        val best = best(LocaleList.forLanguageTags(pick).all() + picked().all() + phone.all(), of)
        spoken = best to of.first()
        if (kept.getString(SPOKEN, null) != best) kept.edit().putString(SPOKEN, best).apply()
        turn(TextUtils.getLayoutDirectionFromLocale(Locale.forLanguageTag(best)) == View.LAYOUT_DIRECTION_RTL)
        return table(best, phone[0], DateFormat.is24HourFormat(context))
    }

    /** What the user picked for this app, here or in the phone's settings. */
    private fun picked(): LocaleList {
        val own = kept.getString(PICK, null)
        if (keeps) return LocaleList.forLanguageTags(own ?: "")
        // The phone got Android 13 since then.
        if (own != null) {
            if (From33.picked(context).isEmpty) keep(own)
            kept.edit().remove(PICK).apply()
        }
        return From33.picked(context)
    }

    private fun keep(pick: String) {
        if (keeps) return kept.edit().putString(PICK, pick).apply()
        From33.keep(context, LocaleList.forLanguageTags(pick))
    }

    /** The phone's settings show these for the app. They change with a release, so no file in the app can say them. */
    private fun offer(of: List<String>) {
        if (Build.VERSION.SDK_INT < 34 || of.size < 2) return
        From33.offer(context, LocaleList.forLanguageTags(of.joinToString(",")))
    }

    private fun turn(mirrored: Boolean) {
        val phone = context.resources.configuration.layoutDirection == View.LAYOUT_DIRECTION_RTL
        this.mirrored = mirrored.takeIf { it != phone }
        if (this.mirrored != null) kept.edit().putBoolean(MIRRORED, mirrored).apply()
    }

    companion object {
        private const val PICK = "language"
        private const val SPOKEN = "spoken"
        private const val MIRRORED = "mirrored"

        /** The last active app language, or else what was picked or the phone's own language. */
        fun current(context: Context): String {
            val prefs = context.getSharedPreferences("drip", Context.MODE_PRIVATE)
            prefs.getString(SPOKEN, null)?.takeIf { it.isNotEmpty() }?.let { return it }
            val picked = if (Build.VERSION.SDK_INT >= 33) {
                From33.picked(context).takeIf { !it.isEmpty }?.get(0)?.toLanguageTag()
            } else {
                prefs.getString(PICK, null)?.takeIf { it.isNotEmpty() }
            }
            return picked ?: Locale.getDefault().toLanguageTag()
        }

        private fun LocaleList.all() = List(size()) { get(it) }

        /**
         * The one of the app's languages that the first of [wants] can read. `LocaleList.getFirstMatch` finds the same, but tells what the
         * user wants and not what the app has.
         */
        fun best(wants: List<Locale>, of: List<String>): String {
            // `zh-TW` is written as `zh-Hant`, and not as `zh`.
            fun full(tag: String) = ULocale.addLikelySubtags(ULocale.forLanguageTag(tag))
            for (want in wants) {
                val wanted = full(want.toLanguageTag())
                val same = of.filter { full(it).run { language == wanted.language && script == wanted.script } }
                (same.find { full(it).country == wanted.country } ?: same.firstOrNull())?.let { return it }
            }
            return of.first()
        }

        /** How numbers, dates and times are written in this [language], in the region of the [phone]. */
        fun table(language: String, phone: Locale, hours24: Boolean): List<String> {
            val made = ULocale.Builder().setLocale(ULocale.forLanguageTag(language)).setUnicodeLocaleKeyword("ca", "gregory")
            if (phone.country.isNotEmpty()) made.setRegion(phone.country)
            val locale = made.build()

            val numbers = NumberFormat.getInstance(locale) as DecimalFormat
            val signs = numbers.decimalFormatSymbols
            val group = numbers.groupingSize
            // Only the newer way to write numbers knows that Spanish has no sign in 1234. Before Android 11 it gets one.
            val thousand = if (Build.VERSION.SDK_INT >= 30) From30.write(1234, locale) else numbers.format(1234)
            val groups = when {
                !numbers.isGroupingUsed || group !in 1..9 -> "000"
                else -> "$group${numbers.secondaryGroupingSize.takeIf { it in 1..9 } ?: group}${if (thousand.length > 4) 1 else 2}"
            }
            val percent = NumberFormat.getPercentInstance(locale).format(0).replace(signs.zeroDigit, '0')
            fun pattern(parts: String) = DateFormat.getBestDateTimePattern(locale.toLocale(), parts)

            val words = DateFormatSymbols(locale)
            fun months(width: Int) = words.getMonths(DateFormatSymbols.FORMAT, width).take(12)
            fun days(width: Int) = words.getWeekdays(DateFormatSymbols.STANDALONE, width).let { of -> (2..7).map { of[it] } + of[1] }
            // Android 14 has a setting for it. Otherwise Android counts from Sunday, which is 1, and Drip from Monday, which is 1.
            val first = (DAYS.indexOf(phone.getUnicodeLocaleType("fw") ?: "") + 1).takeIf { it > 0 }
                ?: ((Calendar.getInstance(locale).firstDayOfWeek + 5) % 7 + 1)
            return listOf(
                language, signs.digits.joinToString(""), signs.decimalSeparator.toString(), signs.groupingSeparator.toString(), groups,
                numbers.negativePrefix, percent, pattern(if (hours24) "Hm" else "hm"), pattern("yMMMd"), pattern("yMMMMd"),
            ) + words.amPmStrings.take(2) + first.toString() +
                months(DateFormatSymbols.ABBREVIATED) + months(DateFormatSymbols.WIDE) + days(DateFormatSymbols.WIDE) +
                pattern("yMMMM") + days(DateFormatSymbols.NARROW) + days(DateFormatSymbols.ABBREVIATED)
        }

        private val DAYS = listOf("mon", "tue", "wed", "thu", "fri", "sat", "sun")

        /** How far the [zone] is ahead of UTC in 1970, then each change until ten years from [now]: when, and how far from there on. */
        fun zone(zone: ZoneId, now: Instant): List<Long> {
            val rules = zone.rules
            val end = now.plus(3653, ChronoUnit.DAYS)
            val all = arrayListOf(rules.getOffset(Instant.EPOCH).totalSeconds * 1000L)
            var next = rules.nextTransition(Instant.EPOCH)
            while (next != null && next.instant < end) {
                all += next.instant.toEpochMilli()
                all += next.offsetAfter.totalSeconds * 1000L
                next = rules.nextTransition(next.instant)
            }
            return all
        }
    }
}

// On their own, because an older phone would check all of [Languages] again at every start. `Newer.kt` of the renderer says why.

@TargetApi(30)
private object From30 {
    fun write(number: Int, locale: ULocale) = NumberFormatter.withLocale(locale).format(number).toString()
}

@TargetApi(34)
private object From33 {
    private val Context.manager get() = getSystemService(LocaleManager::class.java)

    fun phone(context: Context): LocaleList = context.manager.systemLocales
    fun picked(context: Context): LocaleList = context.manager.applicationLocales

    fun keep(context: Context, all: LocaleList) {
        if (picked(context) != all) context.manager.applicationLocales = all
    }

    /** From Android 14 on. */
    fun offer(context: Context, all: LocaleList) {
        if (context.manager.overrideLocaleConfig?.supportedLocales != all) context.manager.overrideLocaleConfig = LocaleConfig(all)
    }
}
