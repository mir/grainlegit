package dev.grainlegit.editor

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import java.io.File
import kotlin.math.hypot

private const val TAG = "GrainlegitBench"

class BenchmarkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Thread({
            runCatching { runModelBenchmark(applicationContext) }
                .onFailure { Log.e(TAG, "Benchmark failed", it) }
            runOnUiThread { finish() }
        }, "Grainlegit benchmark").start()
    }
}

private fun runModelBenchmark(context: Context) {
    val directory = checkNotNull(context.getExternalFilesDir(null))
    val photo = File(directory, "bench.jpg").takeIf { it.exists() }
        ?.let { BitmapFactory.decodeFile(it.absolutePath) } ?: syntheticPhoto()
    Log.i(TAG, "Photo ${photo.width}×${photo.height}")

    val crop = Bitmap.createScaledBitmap(photo, 512, 512, true)
    val pixels = IntArray(512 * 512).also { crop.getPixels(it, 0, 512, 0, 0, 512, 512) }
    val hole = BooleanArray(512 * 512) { index ->
        hypot((index % 512 - 256).toDouble(), (index / 512 - 256).toDouble()) < 90
    }

    val start = SystemClock.elapsedRealtimeNanos()
    MiGan(context).use { model ->
        val load = (SystemClock.elapsedRealtimeNanos() - start) / 1e6
        var result = model.inpaint(pixels, hole)
        val times = timed(10) { result = model.inpaint(pixels, hole) }
        check(pixels.indices.all { hole[it] || result[it] == pixels[it] })
        save(directory, "migan-cpu.png", result, model.size)
        Log.i(TAG, "MI-GAN CPU load ${ms(load)} run median ${ms(times.median())} " +
            "min ${ms(times.min())} model ${ms(model.lastMs)}")
    }
    val unavailable = Sam31.unavailableReason(context)
    if (unavailable == null) {
        Sam31.open(context).use { model ->
            val scaled = Bitmap.createScaledBitmap(photo, Sam31.INPUT, Sam31.INPUT, true)
            val image = IntArray(Sam31.INPUT * Sam31.INPUT)
            try {
                scaled.getPixels(image, 0, Sam31.INPUT, 0, 0, Sam31.INPUT, Sam31.INPUT)
            } finally {
                if (scaled !== photo) scaled.recycle()
            }
            val prep = timed(1) { model.setImage(image) }.single()
            val prompt = listOf(Prompt(0.5f, 0.5f))
            var mask = model.segment(prompt)
            val times = timed(10) { mask = model.segment(prompt) }
            save(directory, "sam31.png",
                IntArray(mask.logits.size) { if (mask.logits[it] > 0f) -1 else 0xFF000000.toInt() }, mask.size)
            Log.i(TAG, "SAM 3.1 prep ${ms(prep)} segment median ${ms(times.median())} " +
                "score ${"%.3f".format(mask.score)} object ${"%.2f".format(mask.objectScore)}")
        }
    } else {
        Log.i(TAG, "SAM 3.1 unavailable: $unavailable")
    }
    if (crop !== photo) crop.recycle()
    photo.recycle()
    Log.i(TAG, "Benchmark finished")
}

private fun timed(count: Int, action: () -> Unit): List<Double> = List(count) {
    val start = SystemClock.elapsedRealtimeNanos()
    action()
    (SystemClock.elapsedRealtimeNanos() - start) / 1e6
}

private fun List<Double>.median() = sorted()[size / 2]
private fun ms(value: Double) = "%.1f ms".format(value)

private fun save(directory: File, name: String, pixels: IntArray, size: Int) {
    val bitmap = Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888)
    File(directory, name).outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    bitmap.recycle()
}

private fun syntheticPhoto(): Bitmap {
    val size = 1024
    val pixels = IntArray(size * size) { index ->
        val x = index % size
        val y = index / size
        val inside = hypot((x - size / 2).toDouble(), (y - size / 2).toDouble()) < 200
        if (inside) 0xFFD04030.toInt() else (0xFF000000.toInt() or ((x / 4) shl 8) or (y / 4))
    }
    return Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888)
}
