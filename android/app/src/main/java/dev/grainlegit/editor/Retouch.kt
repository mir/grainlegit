package dev.grainlegit.editor

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.util.LruCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.File
import java.nio.ByteBuffer
import java.security.MessageDigest
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

/**
 * One object removal, stored as a feathered RGBA patch over oriented source pixels. The patch is
 * saved rather than recomputed so exports never depend on the model, accelerator, or version.
 */
internal data class Retouch(
    val patch: String,
    val left: Int,
    val top: Int,
    val width: Int,
    val height: Int,
    val model: String,
    /** White noise from 0.9, drawn only for patches saved before [grain] existed. */
    val noise: PatchNoise? = null,
    /** Full-resolution detail copied from the surroundings: an offset-128 RGB image over [bounds]. */
    val detail: String? = null,
    /** Grain top-up per grain size, synthesised when the patch is drawn. */
    val grain: PatchGrain? = null,
    val useDetail: Boolean = true,
    val useGrain: Boolean = true,
) {
    val bounds get() = Rect(left, top, left + width, top + height)
    val files get() = listOfNotNull(patch, detail)

    fun encode(): JSONObject = JSONObject().put("patch", patch).put("left", left).put("top", top)
        .put("width", width).put("height", height).put("model", model)
        .put("useDetail", useDetail).put("useGrain", useGrain)
        .also { json ->
            noise?.let { json.put("noise", it.encode()) }
            detail?.let { json.put("detail", it) }
            grain?.let { json.put("grain", it.encode()) }
        }

    companion object {
        fun decode(o: JSONObject) = Retouch(
            o.getString("patch"), o.getInt("left"), o.getInt("top"), o.getInt("width"), o.getInt("height"),
            o.optString("model"), PatchNoise.decode(o.optJSONArray("noise")),
            o.optString("detail").takeIf { it.isNotEmpty() }, PatchGrain.decode(o.optJSONArray("grain")),
            o.optBoolean("useDetail", true), o.optBoolean("useGrain", true),
        )

        fun decodeAll(array: JSONArray?): List<Retouch> =
            if (array == null) emptyList() else List(array.length()) { decode(array.getJSONObject(it)) }
    }
}

internal fun List<Retouch>.encode() = JSONArray().also { array -> forEach { array.put(it.encode()) } }

/**
 * Grain to add over a removal: standard deviations per grain size (finest first) and channel, in
 * 8-bit code values, for a fill drawn without ([plain]) and with ([detailed]) its detail layer.
 * [mix] is the lower-triangular Cholesky factor of the grain's channel correlation. Grain strength
 * follows tone as exp([toneSlope] · (luma − [toneMean])), luma in 8-bit code values.
 */
internal data class PatchGrain(
    val unit: Float,
    val plain: List<Float>,
    val detailed: List<Float>,
    val mix: List<Float>,
    val toneMean: Float = 128f,
    val toneSlope: Float = 0f,
) {
    fun encode(): JSONArray = JSONArray().apply {
        put(unit.toDouble())
        (plain + detailed + mix + listOf(toneMean, toneSlope)).forEach { put(it.toDouble()) }
    }

    companion object {
        private const val BANDS = 12
        private const val SIZE = 1 + 2 * BANDS + 6

        fun decode(array: JSONArray?): PatchGrain? =
            array?.takeIf { it.length() == SIZE || it.length() == SIZE + 2 }?.let {
                fromValues(List(it.length()) { index -> it.getDouble(index).toFloat() })
            }

        fun fromValues(values: List<Float>) = PatchGrain(
            values[0], values.subList(1, 1 + BANDS), values.subList(1 + BANDS, 1 + 2 * BANDS),
            values.subList(1 + 2 * BANDS, SIZE), values.getOrElse(SIZE) { 128f }, values.getOrElse(SIZE + 1) { 0f },
        )
    }
}

/**
 * White noise saved with removals made by Grainlegit 0.9: luma deviation for shadows, midtones and
 * highlights plus chroma, in 8-bit sRGB code values at source resolution. Newer removals store
 * [PatchGrain] instead; this stays so older edits keep rendering the same.
 */
internal data class PatchNoise(val shadows: Float, val midtones: Float, val highlights: Float, val chroma: Float) {
    val visible get() = max(max(shadows, midtones), max(highlights, chroma)) >= MIN_VISIBLE

    fun encode(): JSONArray = JSONArray().put(shadows.toDouble()).put(midtones.toDouble())
        .put(highlights.toDouble()).put(chroma.toDouble())

    companion object {
        const val MIN_VISIBLE = 0.4f

        fun decode(array: JSONArray?): PatchNoise? = array?.takeIf { it.length() == 4 }?.let {
            PatchNoise(it.getDouble(0).toFloat(), it.getDouble(1).toFloat(), it.getDouble(2).toFloat(),
                it.getDouble(3).toFloat())
        }
    }
}

/** Content-addressed patch files in app storage, with a small decoded cache. */
internal object PatchStore {
    private lateinit var directory: File
    private val cache = object : LruCache<String, Bitmap>(160 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    fun init(context: Context) {
        if (!::directory.isInitialized) directory = File(context.filesDir, "retouch").apply { mkdirs() }
    }

    fun save(patch: Bitmap): String {
        val bytes = ByteArrayOutputStream().use { out ->
            check(patch.compress(Bitmap.CompressFormat.PNG, 100, out)) { "Could not encode the patch" }
            out.toByteArray()
        }
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val name = digest.joinToString("") { "%02x".format(it) }.take(32) + ".png"
        val file = File(directory, name)
        if (!file.exists()) {
            val temporary = File(directory, "$name.part")
            temporary.writeBytes(bytes)
            check(temporary.renameTo(file)) { "Could not store the patch" }
        }
        cache.put(name, patch)
        return name
    }

    fun load(name: String): Bitmap = cache[name] ?: run {
        val options = BitmapFactory.Options().apply { inPreferredConfig = Bitmap.Config.ARGB_8888 }
        val bitmap = checkNotNull(BitmapFactory.decodeFile(File(directory, name).absolutePath, options)) {
            "A removal patch is missing"
        }
        cache.put(name, bitmap)
        bitmap
    }

    /** Delete patches that no saved edit references. */
    fun retainOnly(names: Set<String>) {
        directory.listFiles()?.forEach { file -> if (file.name !in names) file.delete() }
    }
}

// ---------------------------------------------------------------------------------------------
// Selection: an 8-bit coverage mask over the output (post-geometry) image at a capped resolution.

/** The in-progress stroke stays a path so the committed bitmap can be reused by the GPU. */
internal class BrushStroke(private val start: Offset, private val radius: Float, add: Boolean) {
    private var last = start
    private var moved = false
    private val path = Path().apply { moveTo(start.x, start.y) }
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
        strokeWidth = 2 * radius
        if (!add) xfermode = PorterDuffXfermode(PorterDuff.Mode.DST_OUT)
    }

    fun extend(point: Offset) {
        if (point == last) return
        path.lineTo(point.x, point.y)
        last = point
        moved = true
    }

    fun draw(canvas: Canvas, color: Int = android.graphics.Color.WHITE) {
        paint.color = color
        if (moved) {
            paint.style = Paint.Style.STROKE
            canvas.drawPath(path, paint)
        } else {
            paint.style = Paint.Style.FILL
            canvas.drawCircle(start.x, start.y, radius, paint)
        }
    }
}

internal class RemovalMask(val bitmap: Bitmap, val scale: Float, val bounds: Rect) : Closeable {
    override fun close() = bitmap.recycle()
}

internal class Selection(val output: androidx.compose.ui.unit.IntSize) {
    val scale = min(1f, MAX_EDGE.toFloat() / max(output.width, output.height))
    val width = max(1, (output.width * scale).roundToInt())
    val height = max(1, (output.height * scale).roundToInt())
    val mask: Bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ALPHA_8)
    private val canvas = Canvas(mask)
    private val history = ArrayDeque<Bitmap>()
    private val pixels by lazy { ByteBuffer.allocate(mask.byteCount) }

    fun checkpoint() {
        history.addLast(mask.copy(Bitmap.Config.ALPHA_8, true))
        while (history.size > 20) history.removeFirst().recycle()
    }

    val canUndo get() = history.isNotEmpty()

    fun undo() {
        val previous = history.removeLastOrNull() ?: return
        mask.eraseColor(0)
        canvas.drawBitmap(previous, 0f, 0f, null)
        previous.recycle()
    }

    fun clear() {
        mask.eraseColor(0)
    }

    /** Clear the selection and its history, after its contents have been removed. */
    fun reset() {
        clear()
        history.forEach { it.recycle() }
        history.clear()
    }

    fun commit(stroke: BrushStroke) {
        checkpoint()
        stroke.draw(canvas)
    }

    /** Union (or subtract) a segmentation (logits spanning the whole output image). */
    fun add(segmentation: Segmentation, subtract: Boolean = false) {
        val size = segmentation.size
        val alpha = ByteArray(size * size) { index ->
            (segmentation.probability(index) * 255f).roundToInt().coerceIn(0, 255).toByte()
        }
        val small = Bitmap.createBitmap(size, size, Bitmap.Config.ALPHA_8)
        small.copyPixelsFromBuffer(ByteBuffer.wrap(alpha))
        val scaled = Bitmap.createScaledBitmap(small, width, height, true)
        if (scaled !== small) small.recycle()
        // Threshold the smooth upscaled probability at 0.5, then merge with the existing selection.
        val incoming = ByteArray(scaled.byteCount)
        val incomingStride = scaled.rowBytes
        scaled.copyPixelsToBuffer(ByteBuffer.wrap(incoming))
        scaled.recycle()
        val current = readPixels()
        val stride = mask.rowBytes
        for (y in 0 until height) for (x in 0 until width) {
            val index = y * stride + x
            val probability = incoming[y * incomingStride + x].toInt() and 0xFF
            // Keep a soft one-step edge around the 0.5 threshold for anti-aliased overlay drawing.
            val value = ((probability - 112) * 8).coerceIn(0, 255)
            val existing = current[index].toInt() and 0xFF
            current[index] = (if (subtract) minOf(existing, 255 - value) else maxOf(existing, value)).toByte()
        }
        pixels.rewind()
        mask.copyPixelsFromBuffer(pixels)
    }

    private fun readPixels(): ByteArray {
        pixels.rewind()
        mask.copyPixelsToBuffer(pixels)
        return pixels.array()
    }

    /** Bounds of selected pixels, in output pixels. */
    fun bounds(): Rect? {
        val pixels = readPixels()
        val stride = mask.rowBytes
        var left = width
        var top = height
        var right = -1
        var bottom = -1
        for (y in 0 until height) for (x in 0 until width) {
            if ((pixels[y * stride + x].toInt() and 0xFF) >= 128) {
                if (x < left) left = x
                if (x > right) right = x
                if (y < top) top = y
                if (y > bottom) bottom = y
            }
        }
        if (right < 0) return null
        return Rect(floor(left / scale).toInt(), floor(top / scale).toInt(),
            ceil((right + 1) / scale).toInt(), ceil((bottom + 1) / scale).toInt())
    }

    fun snapshot(bounds: Rect) = RemovalMask(mask.copy(Bitmap.Config.ALPHA_8, false), scale, bounds)

    fun recycle() {
        mask.recycle()
        history.forEach { it.recycle() }
        history.clear()
    }

    companion object {
        const val MAX_EDGE = 2048
    }
}

// ---------------------------------------------------------------------------------------------
// Removal: crop a context square around the selection, inpaint it, and build a feathered patch.

internal data class RemovalCandidate(val retouch: Retouch, val label: String, val ms: Double)

internal class Remover(
    private val photo: Photo,
    private val layout: GeometryLayout,
    private val resolver: android.content.ContentResolver,
    private val renderer: Renderer,
) {
    /** The grain this photo was exported with, when it is a Grainlegit export. */
    private val baked: BakedGrain? by lazy { readBakedGrain(resolver, photo.uri) }

    /**
     * Decode the context square around [selection] once so several models can fill it. [existing]
     * removals are applied to the context first so successive removals build on each other.
     */
    suspend fun prepare(selection: RemovalMask, existing: List<Retouch>): Prepared {
        val target = MODEL_SIDE
        val sourceSelected = checkNotNull(layout.sourceRegion(selection.bounds)) { "The selection is outside the photo" }
        val context = contextSquare(sourceSelected, photo.size, target)

        // Source pixels for the context square, decoded at the nearest power-of-two reduction.
        var sample = 1
        while (context.width() / (sample * 2) >= target && context.height() / (sample * 2) >= target) sample *= 2
        val decoded = photo.openRegions(resolver).use { it.decode(context, sample) }
        val tile = SourceTile.build(decoded, context, context, IntSize(target, target),
            ownsBitmap = true, retouches = existing)
        return Prepared(selection, context, renderer.readSource(tile), existing)
    }

    private class GrainContext(val pixels: ByteBuffer, val n: Int)

    inner class Prepared internal constructor(
        private val selection: RemovalMask,
        private val context: Rect,
        private val pixels: IntArray,
        private val existing: List<Retouch>,
    ) {
        /**
         * Fill the selection with [model]. With [refine], also copy full-resolution detail from the
         * surroundings and measure the grain to add; this decodes the context at full resolution.
         */
        suspend fun inpaint(model: Inpainter, refine: Boolean = false): RemovalCandidate {
            val size = model.size
            require(pixels.size == size * size)
            val hole = rasterizeHole(selection, context, size)
            val inpainted = model.inpaint(pixels, hole)
            val grain = if (refine && size == MODEL_SIDE) grainResolution() else null
            val retouch = buildPatch(inpainted, hole, context, size, model.id, grain)
            return RemovalCandidate(retouch, model.label, model.lastMs)
        }

        /** The context square at up to [MAX_GRAIN_SIDE] px, with earlier removals applied. */
        private suspend fun grainResolution(): GrainContext {
            val longest = max(context.width(), context.height())
            var sample = 1
            while (longest > sample * MAX_GRAIN_SIDE) sample *= 2
            val decoded = photo.openRegions(resolver).use { it.decode(context, sample) }
            val n = (min(decoded.width, decoded.height) / MODEL_SIDE).coerceIn(1, MAX_GRAIN_SIDE / MODEL_SIDE)
            val side = MODEL_SIDE * n
            val tile = SourceTile.build(decoded, context, context, IntSize(side, side),
                ownsBitmap = true, retouches = existing)
            return GrainContext(renderer.readRefinementContext(tile), n)
        }
    }

    private suspend fun bakedDetail(
        film: BakedGrain, n: Int, fill: IntArray, context: Rect, unit: Float,
        left: Int, top: Int, right: Int, bottom: Int, seed: Int,
    ): Bitmap = bakedDetailLayer(film, renderer, max(photo.size.width, photo.size.height),
        n, fill, context, unit, left, top, right, bottom, seed)

    /** Selection → model-space hole mask, dilated so the fill covers the object's soft edge. */
    private fun rasterizeHole(selection: RemovalMask, context: Rect, size: Int): BooleanArray {
        val matrix = Matrix().apply {
            setScale(1f / selection.scale, 1f / selection.scale)          // mask px → output px
            postConcat(layout.outputToSource())                           // output px → source px
            postTranslate(-context.left.toFloat(), -context.top.toFloat())
            postScale(size.toFloat() / context.width(), size.toFloat() / context.height())
        }
        val coverage = Bitmap.createBitmap(size, size, Bitmap.Config.ALPHA_8)
        Canvas(coverage).drawBitmap(selection.bitmap, matrix, Paint(Paint.FILTER_BITMAP_FLAG))
        val stride = coverage.rowBytes
        val alpha = ByteArray(coverage.byteCount)
        coverage.copyPixelsToBuffer(ByteBuffer.wrap(alpha))
        coverage.recycle()
        val hole = BooleanArray(size * size) { (alpha[it / size * stride + it % size].toInt() and 0xFF) >= 64 }
        return dilate(hole, size, max(3, (size * 0.012f).roundToInt()))
    }

    private suspend fun buildPatch(
        inpainted: IntArray, hole: BooleanArray, context: Rect, size: Int, model: String, grain: GrainContext?,
    ): Retouch {
        val feather = max(2, (size * 0.01f).roundToInt())
        val alpha = featherMask(hole, size, feather)
        // Patch bounds in model pixels: every pixel the feathered mask touches.
        var left = size; var top = size; var right = -1; var bottom = -1
        for (y in 0 until size) for (x in 0 until size) if (alpha[y * size + x] > 0f) {
            left = min(left, x); right = max(right, x); top = min(top, y); bottom = max(bottom, y)
        }
        check(right >= 0) { "Nothing to remove" }
        val w = right - left + 1
        val h = bottom - top + 1
        val cropPixels = IntArray(w * h) { index ->
            val x = left + index % w
            val y = top + index / w
            val a = (alpha[y * size + x] * 255f).roundToInt().coerceIn(0, 255)
            (a shl 24) or (inpainted[y * size + x] and 0xFFFFFF)
        }
        val modelPatch = Bitmap.createBitmap(cropPixels, w, h, Bitmap.Config.ARGB_8888)

        // Map back to source pixels. Store at most twice the model resolution; drawing rescales.
        val sx = context.width().toFloat() / size
        val sy = context.height().toFloat() / size
        val sourceRect = Rect(
            context.left + floor(left * sx).toInt(), context.top + floor(top * sy).toInt(),
            context.left + ceil((right + 1) * sx).toInt(), context.top + ceil((bottom + 1) * sy).toInt(),
        )
        sourceRect.intersect(0, 0, photo.size.width, photo.size.height)
        val storeScale = min(1f, 2f * size / max(context.width(), context.height()))
        val patchWidth = max(1, (sourceRect.width() * storeScale).roundToInt())
        val patchHeight = max(1, (sourceRect.height() * storeScale).roundToInt())
        val patch = Bitmap.createScaledBitmap(modelPatch, patchWidth, patchHeight, true)
        if (patch !== modelPatch) modelPatch.recycle()
        val name = PatchStore.save(patch)
        if (grain == null) return Retouch(name, sourceRect.left, sourceRect.top, sourceRect.width(), sourceRect.height(), model)

        val started = android.os.SystemClock.elapsedRealtime()
        val seed = name.hashCode()
        val unitBaked = (context.width() + context.height()) / (2f * size * grain.n)
        baked?.let { film ->
            val layer = try {
                bakedDetail(film, grain.n, inpainted, context, unitBaked, left, top, right, bottom, seed)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                android.util.Log.w("Grainlegit", "Could not draw the export's grain, matching instead", error)
                null
            }
            if (layer != null) {
                val detailName = PatchStore.save(layer)
                android.util.Log.i("Grainlegit", "Drew the export's grain at ${size * grain.n} px from ${context.width()}×${context.height()} " +
                    "in ${android.os.SystemClock.elapsedRealtime() - started} ms")
                return Retouch(name, sourceRect.left, sourceRect.top, sourceRect.width(), sourceRect.height(), model, detail = detailName)
            }
        }
        val refined = NativeRenderer.refine(grain.pixels, inpainted, hole, alpha,
            intArrayOf(left, top, right, bottom), grain.n, unitBaked, seed)
        currentCoroutineContext().ensureActive()
        val grainTopUp = refined.grain?.let { PatchGrain.fromValues(it.toList()) }
        val detailName = refined.detail?.let {
            PatchStore.save(Bitmap.createBitmap(it, w * grain.n, h * grain.n, Bitmap.Config.ARGB_8888))
        }
        android.util.Log.i("Grainlegit", "Refined at ${size * grain.n} px from ${context.width()}×${context.height()} " +
            "in ${android.os.SystemClock.elapsedRealtime() - started} ms, ${grainTopUp?.detailed}, " +
            "tone ${grainTopUp?.toneMean}/${grainTopUp?.toneSlope}")
        return Retouch(name, sourceRect.left, sourceRect.top, sourceRect.width(), sourceRect.height(), model,
            detail = detailName, grain = grainTopUp)
    }
}

/**
 * Grain for a fill on a Grainlegit export: the fill at grain resolution, rendered through the
 * export's film with and without grain, as an offset-128 layer of the difference. Rendering the clean
 * film too cancels the film's tone mapping, which the export already has.
 */
private suspend fun bakedDetailLayer(
    film: BakedGrain, renderer: Renderer, photoEdge: Int,
    n: Int, fill: IntArray, context: Rect, unit: Float, left: Int, top: Int, right: Int, bottom: Int, seed: Int,
): Bitmap {
    val width = (right - left + 1) * n
    val height = (bottom - top + 1) * n
    val edge = max(1, (photoEdge / unit).roundToInt())
    val pad = NativeRenderer.padding(film.grainy.packed, edge, edge)
    val size = IntSize(width + 2 * pad, height + 2 * pad)
    val localX = left * n - pad
    val localY = top * n - pad
    val local = Rect(localX, localY, localX + size.width, localY + size.height)
    val bitmap = Bitmap.createBitmap(fill, MODEL_SIDE, MODEL_SIDE, Bitmap.Config.ARGB_8888)
    val tile = SourceTile.build(bitmap, IntSize(MODEL_SIDE * n, MODEL_SIDE * n).bounds(), local, size,
        ownsBitmap = true, clampEdges = true)

    // Grain is keyed to position, so place the tile where it sits in the photo at grain resolution.
    val x = max(0, (context.left / unit).roundToInt() + localX)
    val y = max(0, (context.top / unit).roundToInt() + localY)
    val outer = Rect(x, y, x + size.width, y + size.height)
    val inner = Rect(x + pad, y + pad, x + pad + width, y + pad + height)
    val tileSeed = film.seed xor (seed.toLong() * 0x9e3779b97f4a7c15uL.toLong())
    val pixels = renderer.exportTile(tile, outer, inner, IntSize(edge, edge), tileSeed, film.grainy, grainResidual = true)
    return rgbBitmap(pixels, width, height)
}

/** Every removal model runs at this square size. */
internal const val MODEL_SIDE = 512
/** Longest side of the context square for detail transfer, in pixels. */
private const val MAX_GRAIN_SIDE = 3072

/** A square around [selected] with room for context, kept inside the photo where possible. */
internal fun contextSquare(selected: Rect, photo: androidx.compose.ui.unit.IntSize, modelSize: Int): Rect {
    val span = max(selected.width(), selected.height())
    var side = max((span * 2.2f).roundToInt(), min(modelSize, max(photo.width, photo.height)))
    side = min(side, max(photo.width, photo.height))
    // Prefer a side that decodes to exactly MODEL_SIDE·n pixels, so detail and grain are measured
    // and drawn without resampling, which would soften the finest grain.
    // Grow by up to a third, or shrink by up to a tenth when growing would not fit the photo.
    val fits = min(photo.width, photo.height)
    grainSides(side).firstOrNull { it in side * 9 / 10..side * 4 / 3 && it <= fits }?.let { side = it }
    fun place(center: Int, extent: Int): Pair<Int, Int> {
        val length = min(side, extent)
        val start = (center - length / 2).coerceIn(0, extent - length)
        return start to start + length
    }
    val (left, right) = place(selected.centerX(), photo.width)
    val (top, bottom) = place(selected.centerY(), photo.height)
    return Rect(left, top, right, bottom)
}

/**
 * Sides near [side] that a power-of-two decode reduces to exactly MODEL_SIDE·n pixels with
 * 2 ≤ n ≤ MAX_GRAIN_SIDE / MODEL_SIDE: the next one up, then the next one down. Empty at or below
 * one model side.
 */
internal fun grainSides(side: Int): List<Int> {
    if (side <= MODEL_SIDE) return emptyList()
    var sample = 1
    while (side > sample * MAX_GRAIN_SIDE) sample *= 2
    val cell = MODEL_SIDE * sample
    val up = max(2, (side + cell - 1) / cell) * cell
    val down = side / cell * cell
    return listOfNotNull(up, down.takeIf { it < up && it >= 2 * cell })
}

private fun dilate(mask: BooleanArray, size: Int, radius: Int): BooleanArray {
    // Separable square dilation with a circular-ish finish via two passes of half radius.
    fun pass(source: BooleanArray, r: Int, horizontal: Boolean): BooleanArray {
        val result = BooleanArray(source.size)
        for (line in 0 until size) {
            var last = -1_000_000
            // Forward and backward sweeps track the distance to the nearest set pixel on this line.
            val distance = IntArray(size) { Int.MAX_VALUE }
            for (i in 0 until size) {
                val index = if (horizontal) line * size + i else i * size + line
                if (source[index]) last = i
                distance[i] = i - last
            }
            last = 1_000_000
            for (i in size - 1 downTo 0) {
                val index = if (horizontal) line * size + i else i * size + line
                if (source[index]) last = i
                distance[i] = min(distance[i], last - i)
                result[index] = distance[i] <= r
            }
        }
        return result
    }
    return pass(pass(mask, radius, true), radius, false)
}

/** Distance-based feather: 1 inside the hole, falling to 0 over [radius] pixels outside it. */
private fun featherMask(hole: BooleanArray, size: Int, radius: Int): FloatArray {
    val far = (radius + 1).toFloat()
    val distance = FloatArray(size * size) { if (hole[it]) 0f else far }
    // Two-pass chamfer distance transform (3-4 weights scaled to pixels).
    val diagonal = sqrt(2f)
    for (y in 0 until size) for (x in 0 until size) {
        var d = distance[y * size + x]
        if (x > 0) d = min(d, distance[y * size + x - 1] + 1f)
        if (y > 0) {
            d = min(d, distance[(y - 1) * size + x] + 1f)
            if (x > 0) d = min(d, distance[(y - 1) * size + x - 1] + diagonal)
            if (x < size - 1) d = min(d, distance[(y - 1) * size + x + 1] + diagonal)
        }
        distance[y * size + x] = d
    }
    for (y in size - 1 downTo 0) for (x in size - 1 downTo 0) {
        var d = distance[y * size + x]
        if (x < size - 1) d = min(d, distance[y * size + x + 1] + 1f)
        if (y < size - 1) {
            d = min(d, distance[(y + 1) * size + x] + 1f)
            if (x < size - 1) d = min(d, distance[(y + 1) * size + x + 1] + diagonal)
            if (x > 0) d = min(d, distance[(y + 1) * size + x - 1] + diagonal)
        }
        distance[y * size + x] = d
    }
    return FloatArray(size * size) { index ->
        val t = 1f - distance[index] / far
        if (t <= 0f) 0f else t * t * (3f - 2f * t)
    }
}
