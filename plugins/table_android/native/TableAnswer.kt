package plugin.table_android

import android.database.Cursor
import android.database.sqlite.SQLiteCursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteDatabaseCorruptException
import android.database.sqlite.SQLiteFullException
import android.database.sqlite.SQLiteProgram
import android.database.sqlite.SQLiteStatement
import drip.plugin.App
import drip.plugin.Error
import drip.plugin.Tries
import java.io.File
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write
import org.json.JSONArray
import org.json.JSONObject
import plugin.table.Ask
import plugin.table.Cell
import plugin.table.Column
import plugin.table.Does
import plugin.table.How
import plugin.table.If
import plugin.table.Kind
import plugin.table.Plan
import plugin.table.Step
import plugin.table.Table

/** What the app hears instead of a value. Nothing was changed. */
private class Wrong(val why: String) : Exception(why)

class TableAnswer(private val app: App) : Table {
    private val store = store(app.context.getDatabasePath("table.db"))

    override fun write(call: Tries<Unit>, plans: List<Plan>, steps: List<Step>) {
        // The threads for slow work can overtake each other, so each of them takes what has waited longest.
        store.waiting += {
            tried(call) {
                store.write(plans, steps)
                call.done(Unit)
            }
        }
        call.work { store.next() }
    }

    override fun read(call: Tries<List<List<Cell>>>, plan: Plan, ask: Ask) = call.work {
        tried(call) { call.done(store.read(plan, ask)) }
    }

    override fun rows(call: Tries<List<List<Cell>>>, plan: Plan, keys: List<Cell>) = call.work {
        tried(call) { call.done(store.rows(plan, keys)) }
    }

    private fun tried(call: Tries<*>, run: () -> Unit) = try {
        run()
    } catch (wrong: Wrong) {
        call.fail(Error.Failed(wrong.why))
    } catch (_: SQLiteFullException) {
        // SQLite has taken back what it began.
        call.fail(Error.Full)
    } catch (_: SQLiteDatabaseCorruptException) {
        app.trouble("the file with the tables is damaged. It's kept as table.db-damaged, and the next call begins a new one")
        call.fail(Error.Failed("The file with the records is damaged"))
    }

    private companion object {
        val stores = HashMap<File, Store>()

        /** A job has an engine of its own, and works with the same file. */
        fun store(file: File) = synchronized(stores) { stores.getOrPut(file) { Store(file) } }
    }
}

/** One file with all tables of the app. */
internal class Store(private val file: File) {
    val waiting = ConcurrentLinkedQueue<() -> Unit>()

    /** Any number can read, and nobody while one writes. So an answer that SQLite gives in pieces has all pieces from the same moment. */
    private val lock = ReentrantReadWriteLock()
    private var open: SQLiteDatabase? = null

    private var damaged = false

    /** The plans that the file has the columns for. */
    private val fitting = HashSet<Plan>()

    fun next() = lock.write { waiting.remove()() }

    fun write(plans: List<Plan>, steps: List<Step>) = lock.write {
        whole { db ->
            for (plan in plans) if (plan !in fitting) fit(db, plan)
            val puts = plans.map { Puts(db, it) }
            for (step in steps) {
                val plan = plans[step.plan.toInt()]
                when (val does = step.does) {
                    is Does.Put -> puts[step.plan.toInt()].put(does.value)
                    is Does.Remove -> db.compileStatement("DELETE FROM ${plan.table} WHERE ${plan.key.quoted} = ?").use {
                        it.bind(1, does.value)
                        it.executeUpdateDelete()
                    }
                    Does.Clear -> db.execSQL("DELETE FROM ${plan.table}")
                }
            }
            puts.forEach { it.close() }
        }
        fitting += plans
    }

    fun read(plan: Plan, ask: Ask): List<List<Cell>> {
        val sql = StringBuilder("SELECT ").append(if (ask.columns.isEmpty()) "count(*)" else ask.columns.joinToString { it.quoted })
        sql.append(" FROM ").append(plan.table)
        ask.where.forEachIndexed { at, it -> sql.append(if (at == 0) " WHERE " else " AND ").append(it.sql) }
        if (ask.columns.isNotEmpty()) {
            val way = if (ask.down) " DESC" else ""
            // By the key where they are the same, so that the order is always the same.
            sql.append(" ORDER BY ${ask.by.quoted}$way, ${plan.key.quoted}$way")
            if (ask.most > 0) sql.append(" LIMIT ${ask.most}")
        }
        val kinds = ask.columns.map { name -> plan.columns.first { it.name == name }.kind }.ifEmpty { listOf(Kind.Whole) }
        return select(plan, "$sql", ask.where.map { it.value }, kinds)
    }

    /** In pieces, because SQLite takes at most 999 values at once. */
    // fixed: as it says above
    fun rows(plan: Plan, keys: List<Cell>) = keys.chunked(500).flatMap { some ->
        val sql = "SELECT ${plan.columns.joinToString { it.name.quoted }} FROM ${plan.table} WHERE ${plan.key.quoted} IN (${some.joinToString { "?" }})"
        select(plan, sql, some, plan.columns.map { it.kind })
    }

    private fun select(plan: Plan, sql: String, given: List<Cell>, kinds: List<Kind>): List<List<Cell>> {
        val there = lock.read { open != null && plan in fitting }
        // A new release may read before it writes.
        if (!there) write(listOf(plan), emptyList())
        return lock.read {
            val db = open ?: throw SQLiteDatabaseCorruptException()
            // Without a factory of its own, Android takes only texts.
            db.rawQueryWithFactory({ _, driver, table, query ->
                given.forEachIndexed { at, it -> query.bind(at + 1, it) }
                SQLiteCursor(driver, table, query)
            }, sql, null, "").use {
                val rows = ArrayList<List<Cell>>(it.count)
                while (it.moveToNext()) rows += kinds.mapIndexed { at, kind -> it.cell(at, kind) }
                rows
            }
        }
    }

    private fun whole(run: (SQLiteDatabase) -> Unit) {
        val db = database()
        db.beginTransactionNonExclusive()
        try {
            run(db)
            db.setTransactionSuccessful()
        } catch (error: Exception) {
            // Without space SQLite has gone back already, and Android's own error about that would hide this one.
            runCatching { db.endTransaction() }.let {}
            if (error !is Wrong) close()
            throw error
        }
        try {
            db.endTransaction()
        } catch (error: Exception) {
            // SQLite may still be in the middle of it. Closed, the file is as after a stop.
            close()
            throw error
        }
    }

    internal fun database(): SQLiteDatabase {
        open?.let { return it }
        file.parentFile?.mkdirs()
        // Android's own handler removes a damaged file.
        val new = SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.CREATE_IF_NECESSARY or SQLiteDatabase.ENABLE_WRITE_AHEAD_LOGGING) { aside(it) }
        // After a `write` the change is on the disk, whatever this phone does without being told.
        new.execSQL("PRAGMA synchronous = FULL")
        open = new
        // Somebody has to hear that the records are gone.
        if (damaged) throw SQLiteDatabaseCorruptException().also { damaged = false }
        return new
    }

    private fun aside(broken: SQLiteDatabase) {
        // While it's being opened, Android goes on with the same object.
        if (broken.isOpen) broken.close()
        damaged = open == null
        open = null
        fitting.clear()
        for (end in listOf("", "-wal", "-shm")) File(file.path + end).renameTo(File("${file.path}-damaged$end"))
    }

    fun close() = lock.write {
        open?.close()
        open = null
        fitting.clear()
    }

    /** Makes the table, or gives it the columns that are new. What isn't in the plan any more stays, because an older release may come back. */
    private fun fit(db: SQLiteDatabase, plan: Plan) {
        val old = HashMap<String, String>()
        db.rawQuery("PRAGMA table_info(${plan.table})", null).use { while (it.moveToNext()) old[it.getString(1)] = it.getString(2) }
        if (old.isEmpty()) {
            val columns = plan.columns.joinToString { "${it.sql}${if (it.name == plan.key) " PRIMARY KEY NOT NULL" else ""}" }
            return db.execSQL("CREATE TABLE ${plan.table} ($columns)")
        }
        for (column in plan.columns) {
            val kind = old[column.name]
            if (kind == column.kind.sql) continue
            if (kind != null) throw Wrong("`${column.name}` of `${plan.name}` was something else before. Give the new one another name")
            if (column.first == null && db.rawQuery("SELECT 1 FROM ${plan.table} LIMIT 1", null).use { it.count > 0 }) {
                throw Wrong("rows of `${plan.name}` have no `${column.name}`, so it needs a default")
            }
            db.execSQL("ALTER TABLE ${plan.table} ADD COLUMN ${column.sql}")
        }
    }

    /** Puts rows into one table. */
    private class Puts(private val db: SQLiteDatabase, private val plan: Plan) {
        private val names = plan.columns.joinToString { it.name.quoted }
        private val key = plan.columns.indexOfFirst { it.name == plan.key }

        private val add = db.compileStatement("INSERT OR IGNORE INTO ${plan.table} ($names) VALUES (${plan.columns.joinToString { "?" }})")

        /** For a row that is there. It changes only the columns of this release, because another one may know more. */
        private var change: SQLiteStatement? = null

        fun put(row: List<Cell>) {
            row.forEachIndexed { at, it -> add.bind(at + 1, it) }
            if (add.executeUpdateDelete() > 0) return
            val change = change ?: db.compileStatement("UPDATE ${plan.table} SET ${plan.columns.joinToString { "${it.name.quoted} = ?" }} WHERE ${plan.key.quoted} = ?").also { change = it }
            row.forEachIndexed { at, it -> change.bind(at + 1, it) }
            change.bind(row.size + 1, row[key])
            change.executeUpdateDelete()
        }

        fun close() {
            add.close()
            change?.close()
        }
    }
}

/** SQLite sees no difference between `Url` and `URL`, and a type can have either name. */
private val Plan.table get() = name.replace(Regex("[A-Z]")) { "^${it.value}" }.quoted
private val String.quoted get() = "\"${replace("\"", "\"\"")}\""

private val Kind.sql
    get() = when (this) {
        Kind.Whole -> "INTEGER"
        Kind.Number -> "REAL"
        Kind.Words -> "TEXT"
        // SQLite takes it for a text, and the name stays in the list of columns.
        Kind.Parts -> "PARTS_TEXT"
    }

private val Column.sql get() = "${name.quoted} ${kind.sql}${first?.let { " DEFAULT ${it.sql}" } ?: ""}"

private val String.sql get() = "'${replace("'", "''")}'"

/** Parts are a text for SQLite: `["house","A","number",7]`. A number that isn't whole stands in an object, because `2.0` would come back as `2`. */
private val Cell.json: Any
    get() = when (this) {
        Cell.Nothing -> JSONObject.NULL
        is Cell.Whole -> value
        is Cell.Number -> JSONObject().put("num", "$value")
        is Cell.Words -> value
        is Cell.Parts -> JSONArray(value.map { it.json })
    }

private fun cellOf(json: Any): Cell = when (json) {
    is JSONArray -> Cell.Parts(List(json.length()) { cellOf(json.get(it)) })
    is JSONObject -> Cell.Number(json.getString("num").toDouble())
    is Number -> Cell.Whole(json.toLong())
    is String -> Cell.Words(json)
    else -> Cell.Nothing
}

/** Only for a default. Everything else is bound. */
private val Cell.sql
    get() = when (this) {
        Cell.Nothing -> "NULL"
        is Cell.Whole -> "$value"
        is Cell.Number -> if (value.isNaN()) "'NaN'" else if (value.isInfinite()) "${if (value > 0) "" else "-"}9e999" else "$value"
        is Cell.Words -> value.sql
        is Cell.Parts -> json.toString().sql
    }

private val If.sql
    get() = when (how) {
        How.Is -> "${column.quoted} IS ?"
        How.Not -> "${column.quoted} IS NOT ?"
        How.Over -> "${column.quoted} > ?"
        How.Under -> "${column.quoted} < ?"
        // Android's `lower` knows the letters of every language.
        How.Holds -> "instr(lower(${column.quoted}), lower(?)) > 0"
    }

private fun SQLiteProgram.bind(at: Int, cell: Cell) = when (cell) {
    Cell.Nothing -> bindNull(at)
    is Cell.Whole -> bindLong(at, cell.value)
    // SQLite would keep nothing at all.
    is Cell.Number -> if (cell.value.isNaN()) bindString(at, "NaN") else bindDouble(at, cell.value)
    is Cell.Words -> bindString(at, cell.value)
    is Cell.Parts -> bindString(at, "${cell.json}")
}

private fun Cursor.cell(at: Int, kind: Kind): Cell = when {
    isNull(at) -> Cell.Nothing
    kind == Kind.Whole -> Cell.Whole(getLong(at))
    kind == Kind.Words -> Cell.Words(getString(at))
    kind == Kind.Parts -> cellOf(JSONArray(getString(at)))
    getType(at) == Cursor.FIELD_TYPE_STRING -> Cell.Number(Double.NaN)
    else -> Cell.Number(getDouble(at))
}
