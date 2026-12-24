package drip.plugin

import java.io.File

/** A record of a script: its fields, in the order of the source. */
data class Record(val fields: List<Any?>)

/**
 * Values that are read or written one after the other. They are null, Long, Double, Boolean, String, List, Map and [Record].
 * Each value of a script takes one or more, as the compiler lays it out.
 */
class Slots(private val all: MutableList<Any?> = ArrayList()) {
    private var at = 0

    val size get() = all.size

    fun next(): Any? = all[at++]

    /** The fields of a record. */
    fun record() = Slots((next() as Record).fields.toMutableList())

    fun <T> get(kind: Kind<T>): T = kind.read(this)

    fun <T> put(kind: Kind<T>, value: T) = kind.write(value, this)

    fun add(value: Any?) {
        all.add(value)
    }

    fun record(fill: (Slots) -> Unit) = add(Record(Slots().also(fill).all))

    /** The number of a function, for [Caller]. */
    fun function() = next() as Long

    /** An input of a function, which takes one slot as in a list. */
    fun <T> item(kind: Kind<T>, value: T) = apply { add(Kinds.slot(kind, value)) }

    fun take(count: Int) = Slots(MutableList(count) { next() })

    fun toList(): List<Any?> = all
}

/**
 * How values of a type go to a script and come from one. `drip native` writes one for each type of a plugin. [size] is the number of
 * slots, and [canBeEmpty] says that its one slot can also be null, so that `T?` needs no other one.
 */
abstract class Kind<T>(val size: Int, val canBeEmpty: Boolean) {
    abstract fun read(from: Slots): T
    abstract fun write(value: T, to: Slots)

    /** What stands there while there is no value. */
    abstract fun zeros(to: Slots)

    /** The value stays out of the message, because it may be private. */
    protected fun wrong(): Nothing = throw IllegalStateException("a value of another type than the compiler wrote down")
}

/** The slots of an `enum`: first which case it is, and then values, for which the cases share slots. */
class Shared(internal val all: MutableList<Any?>) {
    fun case(number: Int) {
        all[0] = number.toLong()
    }

    fun <T> get(kind: Kind<T>, vararg places: Int): T = kind.read(Slots(places.mapTo(ArrayList()) { all[it] }))

    fun <T> put(kind: Kind<T>, value: T, vararg places: Int) {
        val slots = Slots().also { kind.write(value, it) }
        for (place in places) all[place] = slots.next()
    }
}

/** For an `enum`. [boxed] says that all its slots are in one record, and [zeros] what each holds without a value. */
abstract class CasesKind<T>(private val boxed: Boolean, private val zeros: List<Any?>) : Kind<T>(if (boxed) 1 else zeros.size, boxed) {
    abstract fun read(case: Int, from: Shared): T
    abstract fun write(value: T, to: Shared)

    override fun read(from: Slots): T {
        val slots = if (boxed) from.record() else from.take(size)
        val all = slots.toList().toMutableList()
        return read((all[0] as Long).toInt(), Shared(all))
    }

    override fun write(value: T, to: Slots) {
        val all = Shared(zeros.toMutableList()).also { write(value, it) }.all
        if (boxed) to.add(Record(all)) else all.forEach(to::add)
    }

    override fun zeros(to: Slots) = if (boxed) to.add(null) else zeros.forEach(to::add)
}

/** A picture in a file that a plugin keeps, for `image` in a script. When the file is gone, nothing is shown. */
data class Image(val path: String) {
    /** Another picture needs a file with another name, because what is shown is kept by its name. */
    constructor(file: File) : this(file.absolutePath)
}

/** The kinds of what the language has. */
object Kinds {
    private class Plain<T>(private val zero: Any?, canBeEmpty: Boolean = false) : Kind<T>(1, canBeEmpty) {
        @Suppress("UNCHECKED_CAST")
        override fun read(from: Slots) = from.next() as T
        override fun write(value: T, to: Slots) = to.add(value)
        override fun zeros(to: Slots) = to.add(zero)
    }

    val int: Kind<Long> = Plain(0L)
    val num: Kind<Double> = Plain(0.0)
    val bool: Kind<Boolean> = Plain(false)
    val text: Kind<String> = Plain("", true)

    val image = object : Kind<Image>(1, true) {
        override fun read(from: Slots) = Image(from.next() as String)
        override fun write(value: Image, to: Slots) = to.add(value.path)
        override fun zeros(to: Slots) = to.add("")
    }

    val nil = object : Kind<Unit>(0, false) {
        override fun read(from: Slots) = Unit
        override fun write(value: Unit, to: Slots) = Unit
        override fun zeros(to: Slots) = Unit
    }

    /** Which case, the text of a `fail(err, "why")`, and the message of the last case. */
    val error = object : Kind<Error>(3, false) {
        override fun read(from: Slots): Error {
            val case = (from.next() as Long).toInt()
            from.next()
            val text = from.next() as String
            return when (case) {
                0 -> Error.Offline
                1 -> Error.TimedOut
                2 -> Error.Denied
                3 -> Error.Full
                4 -> Error.Failed(text)
                else -> wrong()
            }
        }

        override fun write(value: Error, to: Slots) {
            to.add(
                when (value) {
                    Error.Offline -> 0L
                    Error.TimedOut -> 1L
                    Error.Denied -> 2L
                    Error.Full -> 3L
                    is Error.Failed -> 4L
                },
            )
            to.add(null)
            to.add((value as? Error.Failed)?.text ?: "")
        }

        override fun zeros(to: Slots) = listOf(0L, null, "").forEach(to::add)
    }

    /** In a list or a map each value takes one slot. */
    private fun <T> item(kind: Kind<T>, slot: Any?): T = when (kind.size) {
        0, 1 -> kind.read(Slots(mutableListOf(slot)))
        else -> kind.read(Slots(mutableListOf(slot)).record())
    }

    internal fun <T> slot(kind: Kind<T>, value: T): Any? {
        val slots = Slots().also { kind.write(value, it) }
        return when (kind.size) {
            0 -> 0L
            1 -> slots.next()
            else -> Record(slots.toList())
        }
    }

    fun <T> list(of: Kind<T>): Kind<List<T>> = object : Kind<List<T>>(1, true) {
        override fun read(from: Slots) = (from.next() as List<*>).map { item(of, it) }
        override fun write(value: List<T>, to: Slots) = to.add(value.map { slot(of, it) })
        override fun zeros(to: Slots) = to.add(emptyList<Any?>())
    }

    /** In the order of the script. Of an `enum`, a key only keeps which case it is. */
    fun <K, V> map(key: Kind<K>, of: Kind<V>): Kind<Map<K, V>> = object : Kind<Map<K, V>>(1, true) {
        override fun read(from: Slots) = (from.next() as Map<*, *>).entries.associate { (k, v) -> key.read(Slots(mutableListOf(k))) to item(of, v) }
        override fun write(value: Map<K, V>, to: Slots) =
            to.add(value.entries.associate { (k, v) -> Slots().also { key.write(k, it) }.next() to slot(of, v) })
        override fun zeros(to: Slots) = to.add(emptyMap<Any?, Any?>())
    }

    fun <T : Any> maybe(of: Kind<T>): Kind<T?> = object : Kind<T?>(if (of.canBeEmpty) 1 else 1 + of.size, false) {
        override fun read(from: Slots): T? {
            if (of.canBeEmpty) {
                val one = from.next() ?: return null
                return of.read(Slots(mutableListOf(one)))
            }
            val there = from.next() as Boolean
            // The zeros are there also when the value isn't.
            val slots = from.take(of.size)
            return if (there) of.read(slots) else null
        }

        override fun write(value: T?, to: Slots) {
            if (value == null) return zeros(to)
            if (!of.canBeEmpty) to.add(true)
            of.write(value, to)
        }

        override fun zeros(to: Slots) {
            if (of.canBeEmpty) return to.add(null)
            to.add(false)
            of.zeros(to)
        }
    }
}
