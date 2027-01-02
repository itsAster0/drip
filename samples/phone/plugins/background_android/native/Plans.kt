package plugin.background_android

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.app.usage.UsageStatsManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PersistableBundle
import android.os.UserManager
import android.util.AtomicFile
import drip.plugin.Word
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId

/**
 * When each job runs. It's on the disk, because Android forgets its alarms at a restart, and none of the app's code runs then but this. A job
 * with `every` belongs to Android's `JobScheduler`. A moment is an alarm, which hands the job to the `JobScheduler` when it comes, so that
 * waiting for the network, trying again and going on after a restart are Android's work in both cases.
 *
 * Jobs opted into `direct_boot: true` mirror only their non-private schedule metadata into device-protected storage so `LOCKED_BOOT_COMPLETED`
 * can restore upcoming alarms before first unlock without touching credential-encrypted storage.
 */
internal class Plans private constructor(
    private val context: Context,
    private val unlocked: () -> Boolean,
) {
    private class Plan(
        /** Its place among the numbers of Android's jobs. */
        val id: Int,
        /** What the script says, or null before it said so: a job can be planned before `main` is over. */
        var word: String? = null,
        var every: Long? = null,
        var at: Long? = null,
        var network: Boolean = false,
        var charging: Boolean = false,
        /** When the one with `at` ran last, or half a day before the phone heard of it. */
        var ran: Long = 0,
        var moment: Long? = null,
        var exact: Boolean = false,
        var directBoot: Boolean = false,
    )

    private val deviceContext = context.createDeviceProtectedStorageContext()
    private val directFile = AtomicFile(File(deviceContext.noBackupFilesDir, DIRECT_FILE))
    private var file: AtomicFile? = null
    private var loaded = false
    private val all = LinkedHashMap<String, Plan>()
    private val jobs = context.getSystemService(JobScheduler::class.java)
    private val alarms = context.getSystemService(AlarmManager::class.java)

    val canBeExact get() = Build.VERSION.SDK_INT < 31 || runCatching { alarms.canScheduleExactAlarms() }.getOrDefault(false)

    /** Loads credential-encrypted plans lazily once the user is unlocked; never touches CE storage while locked. */
    private fun ensureLoaded(): Boolean {
        if (!unlocked()) return false
        if (!loaded) {
            val ce = AtomicFile(File(context.noBackupFilesDir, FILE))
            file = ce
            all.clear()
            all.putAll(read(ce))
            loaded = true
        }
        return true
    }

    @Synchronized
    fun has(name: String) = ensureLoaded() && name in all

    /** These are the jobs of the app now, and there are no others. */
    @Synchronized
    fun know(words: List<Word>) {
        if (!ensureLoaded()) return
        val names = words.mapTo(HashSet()) { it.name }
        for (name in all.keys - names) forget(name)
        for (word in words) {
            val plan = all.getOrPut(word.name, ::new)
            val says = word.fields.toSortedMap().toString()
            if (plan.word == says) continue
            plan.word = says
            plan.at = word.fields["at"] as? Long
            plan.every = (word.fields["every"] as? Long).takeIf { plan.at == null }
            plan.network = word.fields["network"] == true
            plan.charging = word.fields["charging"] == true
            plan.directBoot = word.fields["direct_boot"] == true
            plan.ran = System.currentTimeMillis() - HALF_A_DAY
            // It begins again with its new time.
            jobs.cancel(plan.id)
        }
        look()
    }

    /** One moment for each job, or none. */
    @Synchronized
    fun plan(name: String, moment: Long?, exact: Boolean) {
        if (!ensureLoaded()) return
        val plan = all[name]
        if (plan?.moment == moment && (moment == null || plan?.exact == exact)) return
        all.getOrPut(name, ::new).let {
            it.moment = moment
            it.exact = exact
        }
        look()
    }

    /** Runs what is due, and says when to look again. Whatever happened, such as a restart or another clock, this is right after it. */
    @Synchronized
    fun look() {
        val now = System.currentTimeMillis()
        if (!ensureLoaded()) {
            lookLocked(now)
            return
        }
        for ((name, plan) in all) {
            if (plan.every != null && jobs.getPendingJob(plan.id) == null) takes(repeating(name, plan))
            val moment = plan.moment
            val daily = plan.daily(now)
            if (moment != null && moment <= now || daily != null && daily <= now) {
                // First this, because a second time is better than none if the phone goes off in between.
                val taken = once(name, plan)
                if (moment != null && moment <= now) plan.moment = null
                if (daily != null && daily <= now) plan.ran = now
                if (!taken && plan.moment == null) plan.moment = now + AGAIN
            }
        }
        file?.let { write(it, all, includeWord = true) }
        writeDirect()
        val next = all.values.flatMap { listOfNotNull(it.daily(now), it.moment) }.minOrNull()
        val exact = all.values.filter { it.exact && canBeExact }.mapNotNull { it.moment }.minOrNull()
        armAlarms(now, next, exact)
    }

    /**
     * Direct Boot path (`!isUserUnlocked`): reads only non-private schedule metadata of `direct_boot: true` jobs from device-protected storage
     * and re-arms future alarms. Due moments stay pending until `USER_UNLOCKED` / `BOOT_COMPLETED` when CE storage and the engine are available.
     */
    private fun lookLocked(now: Long) {
        val directPlans = read(directFile)
        val next = directPlans.values.flatMap { listOfNotNull(it.daily(now)?.takeIf { t -> t > now }, it.moment?.takeIf { t -> t > now }) }.minOrNull()
        val exact = directPlans.values.filter { it.exact && canBeExact }.mapNotNull { it.moment?.takeIf { t -> t > now } }.minOrNull()
        armAlarms(now, next, exact)
    }

    private fun armAlarms(now: Long, next: Long?, exactMoment: Long?) {
        val free = Build.VERSION.SDK_INT < 31
        // Where nobody has to allow it, each is exact: another one could be late by three quarters of the time until then.
        val exact = if (free) next else exactMoment
        // Those too that are exact: when the user forbids it later, Android throws that alarm away and tells nobody.
        val about = if (free) null else next?.let { if (it == exact) it else step(it, now, direct) }
        val (one, other) = listOf(wake(1), wake(0))
        if (exact == null) alarms.cancel(one) else try {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, exact, one)
        } catch (_: SecurityException) {
            // The user has forbidden it since we asked. The other alarm comes for this one too.
        }
        if (about == null) alarms.cancel(other) else alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, about, other)
    }

    /**
     * How long before its moment a job gets its alarm without a step before it. Android counts the alarms of an app that is seldom used: two in an
     * hour, then one, then one in a day. A step that takes the last one would make the job an hour late.
     */
    private val direct get() = runCatching { context.getSystemService(UsageStatsManager::class.java)?.appStandbyBucket ?: 0 }.getOrDefault(0).let {
        if (it >= UsageStatsManager.STANDBY_BUCKET_RARE) Long.MAX_VALUE else if (it >= UsageStatsManager.STANDBY_BUCKET_FREQUENT) TWO_AN_HOUR else 0
    }

    private fun Plan.daily(now: Long) = at?.let { daily(it, ran, now, ZoneId.systemDefault()) }

    private fun wake(number: Int): PendingIntent {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return PendingIntent.getBroadcast(context, number, Intent(context, Moments::class.java), flags)
    }

    private fun new() = Plan(generateSequence(FIRST) { it + 2 }.first { id -> all.values.none { it.id == id } })

    private fun forget(name: String) {
        val plan = all.remove(name) ?: return
        jobs.cancel(plan.id)
        jobs.cancel(plan.id + 1)
    }

    private fun info(id: Int, name: String, plan: Plan) = JobInfo.Builder(id, ComponentName(context, JobsService::class.java))
        .setExtras(PersistableBundle().apply { putString("job", name) })
        .setPersisted(true)
        .setRequiresCharging(plan.charging)
        .setRequiredNetworkType(if (plan.network) JobInfo.NETWORK_TYPE_ANY else JobInfo.NETWORK_TYPE_NONE)
        .setBackoffCriteria(JobInfo.DEFAULT_INITIAL_BACKOFF_MILLIS, JobInfo.BACKOFF_POLICY_EXPONENTIAL)

    /** In the second half of each time, or the end of one and the start of the next could be the same minute. */
    private fun repeating(name: String, plan: Plan): JobInfo {
        val every = maxOf(plan.every!!, JobInfo.getMinPeriodMillis())
        return info(plan.id, name, plan).setPeriodic(every, every / 2).build()
    }

    /** Whether Android took it. It throws when an app has too many jobs, or when it is just going down. */
    private fun takes(job: JobInfo) = try {
        jobs.schedule(job) == JobScheduler.RESULT_SUCCESS
    } catch (_: RuntimeException) {
        false
    }

    /** Android hurries only so much work of each app, and refuses what is more. Then it's a job like any other. Says whether Android took it. */
    private fun once(name: String, plan: Plan): Boolean {
        val hurries = Build.VERSION.SDK_INT >= 31 && !plan.charging
        // One that hurries also runs while the phone sleeps. It can't wait for the charger, and may ask for nothing else.
        if (hurries && takes(info(plan.id + 1, name, plan).setExpedited(true).build())) return true
        val job = info(plan.id + 1, name, plan)
        if (Build.VERSION.SDK_INT in 28..30 && !plan.charging) {
            // Right after an alarm, Android lets one with this run while the phone sleeps. It may have no earliest time, but has to ask for
            // something. Without a network to wait for, that is a latest time.
            @Suppress("DEPRECATION")
            job.setImportantWhileForeground(true)
            if (!plan.network) job.setOverrideDeadline(0)
        } else {
            job.setMinimumLatency(0)
        }
        return takes(job.build())
    }

    private fun read(from: AtomicFile): LinkedHashMap<String, Plan> {
        val plans = LinkedHashMap<String, Plan>()
        // Without a file, or with one that is damaged, the app plans everything again when it starts.
        val saved = runCatching { JSONObject(from.readFully().decodeToString()) }.getOrNull() ?: return plans
        // One that is damaged is as none, too.
        for (name in saved.keys()) runCatching {
            val it = saved.getJSONObject(name)
            fun time(key: String) = if (it.has(key)) it.getLong(key) else null
            plans[name] = Plan(
                it.getInt("id"), it.optString("word").ifEmpty { null }, time("every"), time("at"), it.getBoolean("network"),
                it.getBoolean("charging"), it.getLong("ran"), time("moment"), it.getBoolean("exact"), it.optBoolean("directBoot", false),
            )
        }.let {}
        return plans
    }

    private fun writeDirect() {
        val mirrored = LinkedHashMap<String, Plan>()
        for ((name, plan) in all) if (plan.directBoot) mirrored[name] = plan
        if (mirrored.isEmpty()) {
            runCatching { directFile.delete() }.let {}
            return
        }
        write(directFile, mirrored, includeWord = false)
    }

    private fun write(to: AtomicFile, plans: Map<String, Plan>, includeWord: Boolean) {
        val saved = JSONObject()
        for ((name, it) in plans) {
            val one = JSONObject().put("id", it.id).put("every", it.every).put("at", it.at)
            if (includeWord) one.put("word", it.word)
            one.put("network", it.network).put("charging", it.charging).put("ran", it.ran).put("moment", it.moment)
            one.put("exact", it.exact).put("directBoot", it.directBoot)
            saved.put(name, one)
        }
        // On a full disk the old ones stay. The alarms are asked for anyway, and the next change writes it again.
        val out = runCatching { to.startWrite() }.getOrNull() ?: return
        try {
            out.write(saved.toString().encodeToByteArray())
            to.finishWrite(out)
        } catch (_: IOException) {
            to.failWrite(out)
        }
    }

    companion object {
        const val FILE = "background"
        const val DIRECT_FILE = "background_direct_boot"

        /** The first of our numbers, far from those that people pick. Each job has two: for `every`, and for a moment. */
        private const val FIRST = 0x44726970

        // fixed: the middle between one day and the next
        const val HALF_A_DAY = 12 * 60 * 60_000L

        /** When Android didn't take a job, it's asked again after this. */
        private const val AGAIN = 15 * 60_000L // fixed: as often as Android wakes an app at most

        /** So much later than its moment a job may come, when Android has no other reason to wait. */
        const val LATE = 4 * 60_000L // fixed: measured with how late Android is

        /** With two alarms in an hour, one job is 26 minutes late at most with this. More and less of it are both worse. */
        const val TWO_AN_HOUR = 35 * 60_000L // fixed: measured, as it says above

        private var one: Plans? = null

        fun isUnlocked(context: Context): Boolean =
            context.getSystemService(UserManager::class.java)?.isUserUnlocked != false

        @Synchronized
        fun of(context: Context): Plans {
            val app = context.applicationContext
            return one ?: Plans(app) { isUnlocked(app) }.also { one = it }
        }

        /** Fresh instance for tests, allowing a custom locked-state check and isolated ContextWrapper. */
        internal fun createForTest(context: Context, unlocked: () -> Boolean = { isUnlocked(context) }): Plans =
            Plans(context, unlocked)

        /**
         * The next time that it's [at] after midnight, for a job that [ran] then. The phone can be off for days, the user can fly around the
         * world, and both can set the clock. So one that was missed comes late, but not when the next is closer, and never two within half a day.
         */
        fun daily(at: Long, ran: Long, now: Long, zone: ZoneId) = first(at, maxOf(minOf(ran, now) + HALF_A_DAY, now - HALF_A_DAY), zone)

        /**
         * What to ask Android for, so that a job comes at [moment] or at most [LATE] after it. An alarm that isn't exact comes up to three
         * quarters of the time until it too late, and mostly does when the phone sleeps. So this one is early enough for that. When Android
         * comes sooner, because it was awake anyway, there is a next step, which is less than half as long. None is made in the last [direct].
         */
        fun step(moment: Long, now: Long, direct: Long = 0) =
            // fixed: from Android's three quarters
            if (moment - now <= direct) moment else minOf(moment, now + (moment + LATE - now) * 4 / 7)

        /** The first one after [after]. An hour that the clock leaves out in spring becomes the next. */
        private fun first(at: Long, after: Long, zone: ZoneId): Long {
            val day = Instant.ofEpochMilli(after).atZone(zone).toLocalDate()
            val time = LocalTime.MIDNIGHT.plusNanos(at * 1_000_000)
            return generateSequence(day) { it.plusDays(1) }.map { it.atTime(time).atZone(zone).toInstant().toEpochMilli() }.first { it > after }
        }
    }
}
