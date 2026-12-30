package drip.renderer

import android.view.View

/**
 * Moves views whose `place` changed because of the phone's keyboard in the same frames as the keyboard itself.
 * Driven by `From30` on Android 11 and newer; on older phones or when animations are off, nothing is queued here.
 */
internal class KeyboardMoves(private val screen: Screen) {
    private val moves = ArrayList<KeyboardMove>(0)
    private var preparing = false
    private var activeCount = 0
    private var startKeyboard = 0
    private var targetKeyboard = 0
    private var nowKeyboard = 0
    private var startEdge = 0
    private var edgeBottom = 0
    private var fraction = 1f

    val running: Boolean
        get() = (activeCount > 0 || preparing) && targetKeyboard != startKeyboard

    fun prepare() {
        preparing = true
        startKeyboard = nowKeyboard
        startEdge = edgeBottom
    }

    fun insets(keyboard: Int, edge: Int) {
        targetKeyboard = keyboard
        edgeBottom = edge
        if (!preparing && activeCount == 0) {
            nowKeyboard = keyboard
            startKeyboard = keyboard
            startEdge = edge
            fraction = 1f
        } else {
            updateFraction(fraction)
        }
    }

    fun start() {
        activeCount++
        preparing = false
        updateFraction(0f)
        for (i in moves.indices) moves[i].apply(fraction)
    }

    fun progress(keyboard: Int, edge: Int, fallback: Float) {
        nowKeyboard = keyboard
        edgeBottom = edge
        updateFraction(fallback)
        for (i in moves.indices) moves[i].apply(fraction)
    }

    fun end() {
        if (activeCount > 0) activeCount--
        if (activeCount > 0) return
        preparing = false
        nowKeyboard = targetKeyboard
        startKeyboard = targetKeyboard
        startEdge = edgeBottom
        fraction = 1f
        finishAll()
    }

    fun finishAll() {
        for (i in moves.indices) moves[i].finish()
        moves.clear()
    }

    fun add(
        view: View,
        place: Placing,
        fromX: Float,
        fromY: Float,
        fromWidth: Float,
        fromHeight: Float,
    ) {
        cancel(view)
        val move = KeyboardMove(screen, view, place, fromX, fromY, fromWidth, fromHeight)
        moves += move
        move.apply(fraction)
    }

    fun cancel(view: View) {
        for (i in moves.indices.reversed()) {
            if (moves[i].view === view) moves.removeAt(i)
        }
    }

    fun close() {
        moves.clear()
        preparing = false
        activeCount = 0
        fraction = 1f
    }

    private fun updateFraction(fallback: Float) {
        val startCovered = maxOf(startEdge, startKeyboard)
        val targetCovered = maxOf(edgeBottom, targetKeyboard)
        val nowCovered = maxOf(edgeBottom, nowKeyboard)
        fraction = if (targetCovered != startCovered) {
            ((nowCovered - startCovered).toFloat() / (targetCovered - startCovered).toFloat()).coerceIn(0f, 1f)
        } else {
            fallback.coerceIn(0f, 1f)
        }
    }
}

private class KeyboardMove(
    private val screen: Screen,
    val view: View,
    private val place: Placing,
    private val fromX: Float,
    private val fromY: Float,
    private val fromWidth: Float,
    private val fromHeight: Float,
) {
    fun apply(fraction: Float) {
        val nowX = fromX + (place.x - fromX) * fraction
        val nowY = fromY + (place.y - fromY) * fraction
        val nowWidth = maxOf(0, Math.round(fromWidth + (place.width - fromWidth) * fraction))
        val nowHeight = maxOf(0, Math.round(fromHeight + (place.height - fromHeight) * fraction))
        screen.shiftView(view, nowX - place.x, nowY - place.y)
        if (view.left != place.x || view.top != place.y || view.width != nowWidth || view.height != nowHeight) {
            view.fill(place.x, place.y, nowWidth, nowHeight)
            if (view is ScrollPart) view.settle(fromKeyboard = true)
        }
    }

    fun finish() {
        screen.shiftView(view, 0f, 0f)
        if (view.left != place.x || view.top != place.y || view.width != place.width || view.height != place.height) {
            view.fill(place.x, place.y, place.width, place.height)
            if (view is ScrollPart) view.settle(fromKeyboard = true)
        }
    }
}
