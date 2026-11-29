package dev.grainlegit.editor

import ai.onnxruntime.OnnxJavaType
import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import android.content.Context
import android.os.SystemClock
import java.nio.ByteBuffer

/** Inputs are square ARGB crops and a hole mask (true = fill). The result is ARGB. */
internal interface Inpainter : AutoCloseable {
    val id: String
    val label: String
    val size: Int
    val lastMs: Double
    fun inpaint(pixels: IntArray, hole: BooleanArray): IntArray
}

/** Picsart's ONNX pipeline takes planar uint8 RGB and a uint8 mask (255 = keep). */
internal class MiGan(context: Context) : Inpainter {
    override val id = "migan"
    override val label = "MI-GAN"
    override val size = MODEL_SIDE
    override var lastMs = 0.0
        private set

    private val plane = size * size
    private val image = ByteBuffer.allocateDirect(3 * plane)
    private val mask = ByteBuffer.allocateDirect(plane)
    private val runtime = OrtEnvironment.getEnvironment()
    private val model = OrtSession.SessionOptions().use { options ->
        options.setIntraOpNumThreads(4)
        val bytes = context.assets.open("models/migan.onnx").use { it.readBytes() }
        runtime.createSession(bytes, options)
    }

    override fun inpaint(pixels: IntArray, hole: BooleanArray): IntArray {
        require(pixels.size == plane && hole.size == plane)
        for (index in pixels.indices) {
            val pixel = pixels[index]
            image.put(index, (pixel shr 16).toByte())
            image.put(plane + index, (pixel shr 8).toByte())
            image.put(2 * plane + index, pixel.toByte())
            mask.put(index, if (hole[index]) 0 else -1)
        }

        val edge = size.toLong()
        OnnxTensor.createTensor(runtime, image, longArrayOf(1, 3, edge, edge), OnnxJavaType.UINT8).use { rgb ->
            OnnxTensor.createTensor(runtime, mask, longArrayOf(1, 1, edge, edge), OnnxJavaType.UINT8).use { keep ->
                val start = SystemClock.elapsedRealtimeNanos()
                model.run(mapOf("image" to rgb, "mask" to keep)).use { result ->
                    lastMs = (SystemClock.elapsedRealtimeNanos() - start) / 1e6
                    val filled = (result.get(0) as OnnxTensor).byteBuffer
                    check(filled.remaining() == 3 * plane) { "Unexpected MI-GAN output size" }
                    return IntArray(plane) { index ->
                        if (!hole[index]) pixels[index] else {
                            val r = filled[index].toInt() and 255
                            val g = filled[plane + index].toInt() and 255
                            val b = filled[2 * plane + index].toInt() and 255
                            (0xFF shl 24) or (r shl 16) or (g shl 8) or b
                        }
                    }
                }
            }
        }
    }

    override fun close() = model.close()
}
