package dev.grainlegit.editor

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Gainmap
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.ui.unit.IntSize
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * How much brighter than its 8-bit pixels each part of an HDR photo was, over the whole oriented
 * photo. The Fit preview, the detail crop and exports all read the same map, so they agree.
 */
internal class HdrGain private constructor(private val map: Bitmap, val ratios: FloatArray) {
    private var filled: Pair<List<Retouch>, Bitmap>? = null

    /** Maps oriented pixels of a photo of this size to pixels of the map. */
    fun fromPhoto(size: IntSize) = Matrix().apply {
        setScale(map.width.toFloat() / size.width, map.height.toFloat() / size.height)
    }

    /**
     * The map with each removed object's own brightness replaced by that of its surroundings.
     * Otherwise a removed lamp would reappear as a bright spot at lower exposures.
     */
    @Synchronized
    fun without(retouches: List<Retouch>, size: IntSize): Bitmap {
        if (retouches.isEmpty()) return map
        filled?.let { (previous, bitmap) -> if (previous == retouches) return bitmap }
        val mask = Bitmap.createBitmap(map.width, map.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(mask).apply { setMatrix(fromPhoto(size)) }
        val paint = Paint(Paint.FILTER_BITMAP_FLAG)
        for (retouch in retouches) canvas.drawBitmap(PatchStore.load(retouch.patch), null, RectF(retouch.bounds), paint)
        val pixels = map.pixels()
        val hidden = mask.pixels()
        mask.recycle()
        fillUnknown(pixels, BooleanArray(pixels.size) { hidden[it] ushr 24 < 8 }, map.width, map.height)
        val result = Bitmap.createBitmap(pixels, map.width, map.height, Bitmap.Config.ARGB_8888)
        // The renderer may still be reading the previous map, so leave it to the garbage collector.
        filled = retouches to result
        return result
    }

    companion object {
        /** The gain map of a decoded photo, or null for a photo without highlights above white. */
        fun of(gainmap: Gainmap?): HdrGain? {
            // Only maps that brighten the 8-bit image describe what was above its white.
            if (gainmap == null || gainmap.gainmapDirection != Gainmap.GAINMAP_DIRECTION_SDR_TO_HDR) return null
            val ratios = gainmap.ratioMin + gainmap.ratioMax + gainmap.gamma
            if (ratios.any { !it.isFinite() || it <= 0f } || gainmap.ratioMax.all { it <= 1f }) return null
            return HdrGain(gainmap.gainmapContents.toRgba(), ratios)
        }

        private fun Bitmap.toRgba(): Bitmap {
            if (config != Bitmap.Config.ALPHA_8) return copy(Bitmap.Config.ARGB_8888, false)
            // Single-channel maps keep their values in alpha, which a plain copy would draw as black.
            val values = pixels()
            for (i in values.indices) values[i] = (values[i] ushr 24) * 0x010101 or (0xff shl 24)
            return Bitmap.createBitmap(values, width, height, Bitmap.Config.ARGB_8888)
        }

        private fun Bitmap.pixels() = IntArray(width * height).also { getPixels(it, 0, width, 0, 0, width, height) }

        /**
         * Fills unknown pixels from the known ones around them: average the known pixels into an
         * image of half the size, fill that the same way, and read the holes from it.
         */
        private fun fillUnknown(pixels: IntArray, known: BooleanArray, width: Int, height: Int) {
            if (known.all { it } || known.none { it }) return
            val halfWidth = (width + 1) / 2
            val halfHeight = (height + 1) / 2
            val sums = Array(3) { IntArray(halfWidth * halfHeight) }
            val counts = IntArray(halfWidth * halfHeight)
            for (i in pixels.indices) if (known[i]) {
                val cell = i / width / 2 * halfWidth + i % width / 2
                for (c in 0..2) sums[c][cell] += pixels[i] ushr (16 - 8 * c) and 0xff
                counts[cell]++
            }
            val half = IntArray(counts.size) { cell ->
                val count = max(1, counts[cell])
                (0..2).fold(0xff) { colour, c -> (colour shl 8) or sums[c][cell] / count }
            }
            fillUnknown(half, BooleanArray(counts.size) { counts[it] > 0 }, halfWidth, halfHeight)
            // Blend the four nearest cells, so the fill has no visible blocks.
            for (i in pixels.indices) if (!known[i]) {
                val x = ((i % width) - 0.5f) / 2f
                val y = ((i / width) - 0.5f) / 2f
                val left = x.toInt().coerceIn(0, halfWidth - 1)
                val top = y.toInt().coerceIn(0, halfHeight - 1)
                val fx = (x - left).coerceIn(0f, 1f)
                val fy = (y - top).coerceIn(0f, 1f)
                val right = (left + 1).coerceAtMost(halfWidth - 1)
                val bottom = (top + 1).coerceAtMost(halfHeight - 1)
                fun row(y: Int, shift: Int): Float {
                    fun channel(x: Int) = (half[y * halfWidth + x] ushr shift and 0xff).toFloat()
                    return channel(left) * (1 - fx) + channel(right) * fx
                }
                var colour = 0xff
                for (shift in intArrayOf(16, 8, 0)) {
                    colour = (colour shl 8) or (row(top, shift) * (1 - fy) + row(bottom, shift) * fy).roundToInt()
                }
                pixels[i] = colour
            }
        }
    }
}
