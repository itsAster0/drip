package drip.renderer

import android.animation.ValueAnimator
import android.graphics.Shader
import android.os.Build
import android.util.Log

/** A track driving one `num` uniform of a shader. */
internal class ShaderTrack(
    val along: Int,
    val run: Int,
    val source: Node?,
    private val again: Boolean,
    private val ways: FloatArray,
    private val values: FloatArray,
) {
    val end get() = if (again) Float.POSITIVE_INFINITY else ways.last()

    /** Value when animations are disabled: first point for repeating tracks, last for one-shots. */
    val still get() = if (again) values.first() else values.last()

    fun at(place: Float): Float {
        if (ways.isEmpty()) return place
        val first = ways.first()
        val last = ways.last()
        val way = if (again && last > first) first + (place - first).mod(last - first) else place
        if (way <= first) return values.first()
        if (way >= last) return values.last()
        var low = 0
        var high = ways.size - 1
        while (high - low > 1) {
            val middle = (low + high) / 2
            if (ways[middle] <= way) low = middle else high = middle
        }
        val part = (way - ways[low]) / (ways[high] - ways[low])
        return values[low] + (values[high] - values[low]) * part
    }

    fun same(other: ShaderTrack) = along == other.along && run == other.run && source === other.source &&
        again == other.again && ways.contentEquals(other.ways) && values.contentEquals(other.values)
}

internal sealed class ShaderUniform {
    class FloatVal(val value: Float) : ShaderUniform()
    class ColorVal(val colour: Long) : ShaderUniform()
    class TrackVal(val track: ShaderTrack) : ShaderUniform()
    class IntVal(val value: Int) : ShaderUniform()
}

internal class ShaderFill(
    val program: Int,
    val fallback: Long,
    val uniforms: Array<ShaderUniform>,
) {
    val hasTracks: Boolean = uniforms.any { it is ShaderUniform.TrackVal }
    val usesTableColor: Boolean = Colours.inTable(fallback) ||
        uniforms.any { it is ShaderUniform.ColorVal && Colours.inTable(it.colour) }
}

internal fun Reader.shaderFill(shaderCount: Int, find: (Int) -> Node): ShaderFill {
    val program = u16()
    if (program >= shaderCount) fail("the table of shaders has no program $program", at - 2)
    val fallback = colour()
    val count = u8()
    if (count > 32) fail("too many shader uniforms", at - 1)
    val uniforms = Array(count) {
        when (val kind = u8()) {
            0 -> ShaderUniform.FloatVal(f32())
            1 -> ShaderUniform.ColorVal(colour())
            2 -> ShaderUniform.TrackVal(shaderTrack(find))
            3 -> ShaderUniform.IntVal(i32())
            else -> fail("there is no shader uniform $kind", at - 1)
        }
    }
    return ShaderFill(program, fallback, uniforms)
}

private fun Reader.shaderTrack(find: (Int) -> Node): ShaderTrack {
    val along = u8(Follow.PAGES, "the way of a track")
    val number = i32()
    val again = bool()
    val count = u16()
    val ways = FloatArray(count)
    val values = FloatArray(count)
    for (i in 0 until count) {
        ways[i] = f32(-Follow.MOST, Follow.MOST, "a place on a track")
        values[i] = f32(-Follow.MOST, Follow.MOST, "a value of a track")
        if (i > 0 && ways[i] < ways[i - 1]) fail("the points of a track aren't in order", at - 8)
    }
    if (along == Follow.TIME) {
        if (count == 0) fail("a time needs points")
        return ShaderTrack(along, number, null, again, ways, values)
    }
    if (along == Follow.BACK || along == Follow.EVENT) return ShaderTrack(along, number, null, again, ways, values)
    val source = find(number)
    if (if (along == Follow.SCROLLED || along == Follow.PAGES) source.part != SCROLL else !source.isBox) {
        fail("a part ${source.part} can't be followed this way")
    }
    return ShaderTrack(along, 0, source, again, ways, values)
}

/** Compiles AGSL shaders once on the engine thread and caches compiled programs by source text. */
internal class ShaderCompiler {
    private val cache = HashMap<String, Shader?>()
    private val logged = HashSet<String>()

    fun compileAll(sources: List<String>, developing: Boolean): Array<Shader?> {
        if (sources.isEmpty()) return emptyArray()
        return Array(sources.size) { i ->
            val src = sources[i]
            if (cache.containsKey(src)) {
                cache[src]
            } else {
                val compiled = if (Build.VERSION.SDK_INT >= 33) {
                    try {
                        From33.Shaders.compile(src)
                    } catch (t: Throwable) {
                        if (developing && logged.add(src)) {
                            Log.w("drip", "shader $i refused by Android: ${t.message ?: t.javaClass.simpleName}")
                        }
                        null
                    }
                } else {
                    null
                }
                cache[src] = compiled
                compiled
            }
        }
    }
}

/** Main-thread shader program and fill tables. Only created when an app uses shaders. */
internal class Shaders {
    private var programs: Array<Shader?> = emptyArray()
    private var paints: List<ShaderFill> = emptyList()

    /** Incremented whenever [programs] or [paints] change. */
    var version = 0
        private set

    val programCount get() = programs.size
    val compiledCount get() = programs.count { it != null }
    val refusedCount get() = programs.count { it == null }

    fun swapPrograms(new: Array<Shader?>) {
        programs = new
        version++
    }

    fun swapPaints(new: List<ShaderFill>) {
        paints = new
        version++
    }

    fun paint(index: Int): ShaderFill? = paints.getOrNull(index)

    fun usesTableColor(index: Int): Boolean = paints.getOrNull(index)?.usesTableColor == true

    fun fallback(colour: Long, colours: Colours): Int {
        val fill = paints.getOrNull(Colours.index(colour)) ?: return 0
        return colours.of(fill.fallback)
    }

    /**
     * Binds uniforms on the cached `RuntimeShader` for [colour] and returns it, or `null` if unavailable
     * (API < 33, software canvas, refused shader, or uniform mismatch) so the caller draws [fallback].
     */
    fun bind(
        colour: Long,
        orgX: Float,
        orgY: Float,
        width: Float,
        height: Float,
        unit: Float,
        rtl: Boolean,
        colours: Colours,
        tracks: ShaderTracks?,
        back: BackGesture,
        hardwareAccelerated: Boolean,
    ): Shader? = bindPaint(
        Colours.index(colour),
        orgX,
        orgY,
        width,
        height,
        unit,
        rtl,
        colours,
        tracks,
        back,
        hardwareAccelerated,
    )

    fun bindPaint(
        paintIndex: Int,
        orgX: Float,
        orgY: Float,
        width: Float,
        height: Float,
        unit: Float,
        rtl: Boolean,
        colours: Colours,
        tracks: ShaderTracks?,
        back: BackGesture,
        hardwareAccelerated: Boolean,
    ): Shader? {
        if (!hardwareAccelerated || Build.VERSION.SDK_INT < 33) return null
        val fill = paints.getOrNull(paintIndex) ?: return null
        val program = programs.getOrNull(fill.program) ?: return null
        return From33.Shaders.bind(
            program,
            fill,
            orgX,
            orgY,
            width,
            height,
            unit,
            rtl,
            colours,
            tracks,
            back,
        )
    }
}

/**
 * Per-view state for shader track uniforms (time start timestamps and scroll/drag sources).
 * Only allocated for views that actually have tracked shader uniforms.
 */
internal class ShaderTracks {
    private var tracks: Array<ShaderTrack> = emptyArray()
    private var began = LongArray(0)
    private var values = FloatArray(0)
    private val sources = ArrayList<Source>(0)

    var hasTime = false
        private set
    var hasSource = false
        private set

    /** True while at least one time track has not reached its end. */
    var running = false
        private set

    fun update(owner: Follower, back: BackGesture, list: List<ShaderTrack>) {
        detachSources(owner)
        val oldTracks = tracks
        val oldBegan = began
        val oldValues = values
        val next = list.toTypedArray()
        val nextBegan = LongArray(next.size)
        val nextValues = FloatArray(next.size)
        for (i in next.indices) {
            val old = oldTracks.indexOfFirst { it.same(next[i]) }
            if (old >= 0) {
                nextBegan[i] = oldBegan[old]
                nextValues[i] = oldValues[old]
            } else {
                nextBegan[i] = NOT_YET
            }
        }
        tracks = next
        began = nextBegan
        values = nextValues
        hasTime = false
        hasSource = false
        for (i in tracks.indices) {
            val t = tracks[i]
            if (t.along == Follow.TIME) {
                hasTime = true
            } else {
                hasSource = true
                val src = sourceOf(t, back)
                if (src != null && src !in sources) {
                    sources += src
                    if (owner !in src.followers) src.followers += owner
                }
            }
        }
        val anim = ValueAnimator.areAnimatorsEnabled()
        running = hasTime && anim
        sampleStatic(back, anim)
    }

    fun clear(owner: Follower) {
        detachSources(owner)
        tracks = emptyArray()
        began = LongArray(0)
        values = FloatArray(0)
        hasTime = false
        hasSource = false
        running = false
    }

    private fun detachSources(owner: Follower) {
        for (i in sources.indices) sources[i].followers.remove(owner)
        sources.clear()
    }

    fun hasSourceRef(source: Source): Boolean = source in sources

    private fun sampleStatic(back: BackGesture, animate: Boolean) {
        for (i in tracks.indices) {
            val t = tracks[i]
            values[i] = when {
                t.along != Follow.TIME -> t.at(sourceOf(t, back)?.way(t.along) ?: 0f)
                !animate -> t.still
                began[i] == NOT_YET -> t.at(0f)
                else -> values[i]
            }
        }
    }

    /** Advances time tracks at [now] ms. Returns true if more frames are needed. */
    fun step(now: Long, back: BackGesture): Boolean {
        if (!hasTime) {
            running = false
            return false
        }
        if (!ValueAnimator.areAnimatorsEnabled()) {
            sampleStatic(back, false)
            running = false
            return false
        }
        var goesOn = false
        for (i in tracks.indices) {
            val t = tracks[i]
            if (t.along != Follow.TIME) continue
            if (began[i] == NOT_YET) began[i] = now
            val elapsed = (now - began[i]).coerceAtLeast(0L)
            if (elapsed < t.end) goesOn = true
            values[i] = t.at(elapsed.toFloat())
        }
        running = goesOn
        return goesOn
    }

    fun moved(back: BackGesture) {
        for (i in tracks.indices) {
            val t = tracks[i]
            if (t.along == Follow.TIME) continue
            values[i] = t.at(sourceOf(t, back)?.way(t.along) ?: 0f)
        }
    }

    fun valueOf(track: ShaderTrack, back: BackGesture): Float {
        for (i in tracks.indices) {
            if (tracks[i] === track) return values[i]
        }
        return when {
            track.along != Follow.TIME -> track.at(sourceOf(track, back)?.way(track.along) ?: 0f)
            !ValueAnimator.areAnimatorsEnabled() -> track.still
            else -> track.at(0f)
        }
    }

    private fun sourceOf(track: ShaderTrack, back: BackGesture): Source? = when (track.along) {
        Follow.BACK -> back
        Follow.EVENT -> back.screen.told(track.run)
        else -> track.source?.view as Source?
    }

    private companion object {
        const val NOT_YET = -1L
    }
}
