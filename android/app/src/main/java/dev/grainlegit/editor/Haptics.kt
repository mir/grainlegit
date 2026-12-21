package dev.grainlegit.editor

import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.View

// Click stops for sliders: each haptic matches something the user can see (a step, the default, an end).
// Frequent feedback is faint and throttled; the default and the ends are firmer. System constants keep
// the OEM tuning and honour the user's touch feedback setting.
// Ends use VIRTUAL_KEY because it maps to a click, firmer than SEGMENT_TICK's tick; Android has no constant
// for a slider's limit.
internal class SliderHaptics(private val view: View) {
    private var lastStep: Int? = null
    private var lastTick = 0L
    private var atEnd = false

    // Call when a drag starts, so the first reading only sets the baseline.
    fun reset(step: Int) {
        lastStep = step
        atEnd = false
    }

    // [step] is the slider's current stop out of [stops]; [defaultStep] is the default's stop, if any.
    fun step(step: Int, stops: Int, defaultStep: Int?, everyStopIsFirm: Boolean = false) {
        val previous = lastStep
        lastStep = step
        if (previous == null || previous == step) return
        val end = step <= 0 || step >= stops
        if (end) {
            if (!atEnd) perform(HapticFeedbackConstants.VIRTUAL_KEY)
            atEnd = true
            return
        }
        atEnd = false
        val crossedDefault = defaultStep != null && defaultStep in minOf(previous, step)..maxOf(previous, step) &&
            defaultStep != previous
        when {
            crossedDefault || everyStopIsFirm -> perform(HapticFeedbackConstants.SEGMENT_TICK)
            else -> {
                val now = SystemClock.uptimeMillis()
                if (now - lastTick < minTickGapMs) return
                lastTick = now
                perform(HapticFeedbackConstants.SEGMENT_FREQUENT_TICK)
            }
        }
    }

    // For a continuous value in 0..1 drawn over [lines] grid divisions: a tick per grid line crossed,
    // a firmer one on the [neutral] line, and a click on reaching 0 or 1.
    fun crossLines(from: Float, to: Float, lines: Int, neutral: Int) {
        if (from == to) return
        if (to <= 0f || to >= 1f) {
            if (from > 0f && from < 1f) perform(HapticFeedbackConstants.VIRTUAL_KEY)
            return
        }
        val low = minOf(from, to) * lines
        val high = maxOf(from, to) * lines
        // A line counts as crossed when the value moves onto or past it, not when it leaves it.
        val crossed = (1 until lines).filter { line -> if (to > from) line > low && line <= high else line >= low && line < high }
        if (crossed.isEmpty()) return
        if (neutral in crossed) perform(HapticFeedbackConstants.SEGMENT_TICK)
        else perform(HapticFeedbackConstants.SEGMENT_FREQUENT_TICK)
    }

    fun confirm() = perform(HapticFeedbackConstants.CONFIRM)

    private fun perform(constant: Int) {
        view.performHapticFeedback(constant)
    }

    private companion object {
        // A tick plays for about 50 ms on the Xiaomi 17 Ultra; closer ticks cut each other off into a buzz.
        const val minTickGapMs = 50L
    }
}
