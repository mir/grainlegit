package dev.grainlegit.editor

import android.graphics.Bitmap
import android.graphics.Matrix
import android.graphics.Rect
import androidx.compose.ui.unit.IntSize
import java.util.concurrent.atomic.AtomicLong

/** An oriented bitmap region and the layers and transform needed to prepare it on the GPU. */
internal class SourceTile private constructor(
    @JvmField val bitmap: Bitmap?,
    val size: IntSize,
    @JvmField val spec: FloatArray,
    @JvmField val layers: Array<Bitmap?>,
    @JvmField val layerKeys: Array<String?>,
    @JvmField val patchSettings: FloatArray,
    @JvmField val gain: Bitmap?,
    @JvmField val gainSettings: FloatArray?,
    private val ownsBitmap: Boolean,
) {
    @JvmField val token = nextToken.incrementAndGet()

    fun release() {
        if (ownsBitmap) bitmap?.recycle()
    }

    companion object {
        fun build(
            bitmap: Bitmap?, region: Rect, output: Rect, size: IntSize, ownsBitmap: Boolean,
            retouches: List<Retouch> = emptyList(), outputToSource: Matrix? = null, clampEdges: Boolean = false,
            photo: Photo? = null,
        ): SourceTile {
            val sx = if (bitmap != null) bitmap.width.toFloat() / region.width() else 1f
            val sy = if (bitmap != null) bitmap.height.toFloat() / region.height() else 1f
            val toPhoto = Matrix().apply {
                setScale(output.width().toFloat() / size.width, output.height().toFloat() / size.height)
                postTranslate(output.left.toFloat(), output.top.toFloat())
                if (outputToSource != null) postConcat(outputToSource)
            }
            val transform = Matrix(toPhoto).apply {
                postTranslate(-region.left.toFloat(), -region.top.toFloat())
                postScale(sx, sy)
            }
            val matrix = FloatArray(9).also(transform::getValues)
            val spec = floatArrayOf(size.width.toFloat(), size.height.toFloat(),
                region.left.toFloat(), region.top.toFloat(), 1f / sx, 1f / sy, if (clampEdges) 1f else 0f) + matrix

            val touching = if (bitmap == null) emptyList() else retouches.filter { Rect.intersects(it.bounds, region) }
            val layers = arrayOfNulls<Bitmap>(touching.size * 2)
            val keys = arrayOfNulls<String>(layers.size)
            val params = FloatArray(touching.size * PATCH_FLOATS)
            try {
                for ((i, retouch) in touching.withIndex()) {
                    val fill = PatchStore.load(retouch.patch)
                    val detail = retouch.detail?.takeIf { retouch.useDetail }?.let(PatchStore::load)
                        ?.takeIf { sx * retouch.width >= 0.5f * it.width }
                    layers[2 * i] = fill
                    layers[2 * i + 1] = detail
                    keys[2 * i] = retouch.patch
                    keys[2 * i + 1] = retouch.detail.takeIf { detail != null }
                    val offset = i * PATCH_FLOATS
                    val bounds = retouch.bounds
                    val seed = retouch.patch.hashCode()
                    floatArrayOf(
                        (bounds.left - region.left) * sx, (bounds.top - region.top) * sy,
                        (bounds.right - region.left) * sx, (bounds.bottom - region.top) * sy,
                        (seed and 65535).toFloat(), (seed ushr 16).toFloat(),
                    ).copyInto(params, offset)
                    val grain = retouch.grain?.takeIf { retouch.useGrain }
                    if (grain != null) {
                        val amplitudes = if (detail == null) grain.plain else grain.detailed
                        if (amplitudes.any { it >= 0.05f }) {
                            val words = listOf(grain.unit, grain.toneMean, grain.toneSlope) + amplitudes + grain.mix
                            words.toFloatArray().copyInto(params, offset + 10)
                        }
                    } else retouch.noise?.takeIf { it.visible }?.let { noise ->
                        floatArrayOf(noise.shadows, noise.midtones, noise.highlights, noise.chroma).copyInto(params, offset + 6)
                    }
                }
            } catch (error: Throwable) {
                if (ownsBitmap) bitmap?.recycle()
                throw error
            }
            // The gain map covers the whole photo, so it needs the pixels before any cropping.
            val gain = photo?.gain
            val gainSettings = gain?.let {
                val toGain = Matrix(toPhoto).apply { postConcat(it.fromPhoto(photo.size)) }
                FloatArray(9).also(toGain::getValues) + it.ratios
            }
            return SourceTile(bitmap, size, spec, layers, keys, params, gain?.without(retouches, photo.size),
                gainSettings, ownsBitmap)
        }

        private val nextToken = AtomicLong()
        private const val PATCH_FLOATS = 31
    }
}
