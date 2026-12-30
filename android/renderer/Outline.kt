package drip.renderer

import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.Region

internal const val MOST_OUTLINE_STEPS = 50_000
internal const val MOST_MOVING_OUTLINE_STEPS = 2_000
private const val OUTLINE_BOUND = 100_000f
private const val PART_SAMPLES = 96

internal const val STEP_MOVE: Byte = 0
internal const val STEP_LINE: Byte = 1
internal const val STEP_CURVE: Byte = 2
internal const val STEP_CLOSE: Byte = 3

/** Flat path read from change 37 (`outline`). */
internal class OutlinePath(val kinds: ByteArray, val points: FloatArray) {
    val isEmpty get() = kinds.isEmpty()

    fun sameKinds(other: OutlinePath): Boolean = kinds.contentEquals(other.kinds)

    fun writeTo(target: Path) {
        target.rewind()
        var place = 0
        for (i in kinds.indices) {
            when (kinds[i]) {
                STEP_MOVE -> {
                    target.moveTo(points[place], points[place + 1])
                    place += 2
                }
                STEP_LINE -> {
                    target.lineTo(points[place], points[place + 1])
                    place += 2
                }
                STEP_CURVE -> {
                    target.cubicTo(
                        points[place],
                        points[place + 1],
                        points[place + 2],
                        points[place + 3],
                        points[place + 4],
                        points[place + 5],
                    )
                    place += 6
                }
                STEP_CLOSE -> target.close()
            }
        }
    }
}

internal class OutlineSteps(val at: Float, val first: OutlinePath, val second: OutlinePath?)

internal fun Reader.outline(): OutlineSteps? {
    val start = at
    val place = f32(0f, 1f, "an outline place")
    val first = outlinePath()
    val second = outlinePath()
    if (first.isEmpty && !second.isEmpty) {
        fail("an outline needs a first path before a second", start)
    }
    if (!second.isEmpty && first.kinds.size + second.kinds.size > MOST_MOVING_OUTLINE_STEPS) {
        fail("too many steps in a moving outline", start)
    }
    if (first.isEmpty) return null
    return OutlineSteps(place, first, second.takeIf { !it.isEmpty })
}

private fun Reader.outlinePath(): OutlinePath {
    val countAt = at
    val count = i32()
    if (count < 0 || count > MOST_OUTLINE_STEPS) fail("too many steps in an outline", countAt)
    val kinds = ByteArray(count)
    var floats = FloatArray(minOf(count * 2, 256))
    var used = 0
    fun ensure(more: Int) {
        if (used + more <= floats.size) return
        var size = maxOf(floats.size * 2, used + more)
        if (size < 16) size = 16
        floats = floats.copyOf(size)
    }
    for (i in 0 until count) {
        val step = u8()
        if (step > 3) fail("a path has no step $step", at - 1)
        kinds[i] = step.toByte()
        when (step) {
            0, 1 -> {
                ensure(2)
                floats[used++] = f32(-OUTLINE_BOUND, OUTLINE_BOUND, "an outline point")
                floats[used++] = f32(-OUTLINE_BOUND, OUTLINE_BOUND, "an outline point")
            }
            2 -> {
                ensure(6)
                repeat(6) {
                    floats[used++] = f32(-OUTLINE_BOUND, OUTLINE_BOUND, "an outline point")
                }
            }
        }
    }
    return OutlinePath(kinds, if (used == floats.size) floats else floats.copyOf(used))
}

/**
 * Reusable clip path and touch hit-test area for a box.
 * Supports static paths, direct point mixing (when both paths share step kinds),
 * and one-time `PathMeasure` sampling per closed part (when their step kinds differ), with zero allocations per frame.
 */
internal class OutlineClip(steps: OutlineSteps) {
    val stillAt = steps.at
    val path = Path()

    private val stepKinds: ByteArray?
    private val fromPoints: FloatArray?
    private val toPoints: FloatArray?
    private val fromParts: Array<FloatArray>?
    private val toParts: Array<FloatArray>?
    private var nowAt = -1f

    private val inside = Region()
    private val bounds = Region()
    private var insideStale = true
    private var insideWidth = -1
    private var insideHeight = -1

    init {
        val second = steps.second
        if (second == null) {
            stepKinds = null
            fromPoints = null
            toPoints = null
            fromParts = null
            toParts = null
            steps.first.writeTo(path)
            nowAt = 0f
        } else if (steps.first.sameKinds(second)) {
            stepKinds = steps.first.kinds
            fromPoints = steps.first.points
            toPoints = second.points
            fromParts = null
            toParts = null
            setAt(steps.at)
        } else {
            val firstPath = Path().also(steps.first::writeTo)
            val secondPath = Path().also(second::writeTo)
            val mostParts = maxOf(countParts(firstPath), countParts(secondPath))
            val samplesPerPart = minOf(PART_SAMPLES, maxOf(24, (PART_SAMPLES * 2) / maxOf(1, mostParts)))
            val firstSampled = sampleParts(firstPath, samplesPerPart)
            val secondSampled = sampleParts(secondPath, samplesPerPart)
            val totalParts = maxOf(firstSampled.size, secondSampled.size)
            stepKinds = null
            fromPoints = null
            toPoints = null
            fromParts = Array(totalParts) { index ->
                if (index < firstSampled.size) firstSampled[index] else collapsedCenter(secondSampled[index])
            }
            toParts = Array(totalParts) { index ->
                if (index < secondSampled.size) secondSampled[index] else collapsedCenter(firstSampled[index])
            }
            setAt(steps.at)
        }
    }

    /** Updates the morphed path to [value] (0..1). Returns true when the path changed. */
    fun setAt(value: Float): Boolean {
        val clamped = value.coerceIn(0f, 1f)
        if (clamped == nowAt) return false
        val kinds = stepKinds
        if (kinds != null) {
            val from = fromPoints ?: return false
            val to = toPoints ?: return false
            nowAt = clamped
            insideStale = true
            path.rewind()
            var place = 0
            for (i in kinds.indices) {
                when (kinds[i]) {
                    STEP_MOVE -> {
                        path.moveTo(
                            mix(from[place], to[place], clamped),
                            mix(from[place + 1], to[place + 1], clamped),
                        )
                        place += 2
                    }
                    STEP_LINE -> {
                        path.lineTo(
                            mix(from[place], to[place], clamped),
                            mix(from[place + 1], to[place + 1], clamped),
                        )
                        place += 2
                    }
                    STEP_CURVE -> {
                        path.cubicTo(
                            mix(from[place], to[place], clamped),
                            mix(from[place + 1], to[place + 1], clamped),
                            mix(from[place + 2], to[place + 2], clamped),
                            mix(from[place + 3], to[place + 3], clamped),
                            mix(from[place + 4], to[place + 4], clamped),
                            mix(from[place + 5], to[place + 5], clamped),
                        )
                        place += 6
                    }
                    STEP_CLOSE -> path.close()
                }
            }
            return true
        }
        val firstParts = fromParts ?: return false
        val secondParts = toParts ?: return false
        nowAt = clamped
        insideStale = true
        path.rewind()
        for (partIndex in firstParts.indices) {
            val from = firstParts[partIndex]
            val to = secondParts[partIndex]
            if (from.size < 2 || to.size < 2) continue
            path.moveTo(mix(from[0], to[0], clamped), mix(from[1], to[1], clamped))
            var place = 2
            while (place + 1 < from.size) {
                path.lineTo(mix(from[place], to[place], clamped), mix(from[place + 1], to[place + 1], clamped))
                place += 2
            }
            path.close()
        }
        return true
    }

    /** True when the touch at `(x, y)` in this box lies inside the current clip path. */
    fun contains(x: Float, y: Float, width: Int, height: Int): Boolean {
        if (width <= 0 || height <= 0) return false
        if (insideStale || insideWidth != width || insideHeight != height) {
            bounds.set(0, 0, width, height)
            inside.setPath(path, bounds)
            insideStale = false
            insideWidth = width
            insideHeight = height
        }
        return inside.contains(Math.round(x), Math.round(y))
    }

    private companion object {
        fun mix(start: Float, end: Float, part: Float): Float = start + (end - start) * part

        fun countParts(source: Path): Int {
            val measure = PathMeasure(source, false)
            var count = 0
            do {
                if (measure.length > 0f) count++
            } while (measure.nextContour())
            return count
        }

        fun sampleParts(source: Path, samplesPerPart: Int): List<FloatArray> {
            val parts = ArrayList<FloatArray>()
            val measure = PathMeasure(source, false)
            val spot = FloatArray(2)
            do {
                val length = measure.length
                if (length <= 0f) continue
                val points = FloatArray(samplesPerPart * 2)
                for (i in 0 until samplesPerPart) {
                    val distance = length * i / samplesPerPart
                    measure.getPosTan(distance, spot, null)
                    points[i * 2] = spot[0]
                    points[i * 2 + 1] = spot[1]
                }
                parts += points
            } while (measure.nextContour())
            return parts
        }

        fun collapsedCenter(part: FloatArray): FloatArray {
            val count = part.size / 2
            if (count == 0) return FloatArray(0)
            var sumX = 0f
            var sumY = 0f
            var place = 0
            while (place + 1 < part.size) {
                sumX += part[place]
                sumY += part[place + 1]
                place += 2
            }
            val centerX = sumX / count
            val centerY = sumY / count
            val collapsed = FloatArray(part.size)
            place = 0
            while (place + 1 < collapsed.size) {
                collapsed[place] = centerX
                collapsed[place + 1] = centerY
                place += 2
            }
            return collapsed
        }
    }
}
