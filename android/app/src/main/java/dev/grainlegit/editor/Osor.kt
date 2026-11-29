package dev.grainlegit.editor

import ai.onnxruntime.OnnxJavaType
import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtEpDevice
import ai.onnxruntime.OrtSession
import ai.onnxruntime.TensorInfo
import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.util.Half
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.security.MessageDigest
import java.util.Random
import java.util.zip.ZipInputStream
import kotlin.math.exp
import kotlin.math.sqrt

internal class OsorAssets(private val context: Context) {
    private data class Graph(val pack: Int, val name: String, val size: Long, val sha256: String) {
        val wrapper get() = name.removeSuffix("_qnn.bin") + ".onnx"
        fun installed(dir: File) = File(dir, name).let { it.isFile && it.length() == size }
    }

    val directory = File(context.noBackupFilesDir, "osor-sm8850-phase2-1")
    private val graphs by lazy {
        context.assets.open("$ASSETS/contexts.tsv").bufferedReader().useLines { lines ->
            lines.map { line ->
                val (pack, name, bytes, sha256) = line.split('\t')
                Graph(pack.toInt(), name, bytes.toLong(), sha256)
            }.toList()
        }
    }
    private val wrappers by lazy { graphs.map { it.wrapper } + "pipeline.json" }
    val installed: Boolean
        get() = wrappers.all { File(directory, it).isFile } && graphs.all { it.installed(directory) }

    fun license(): String = context.assets.open("licenses/OSOR-SDXL-Model.txt").bufferedReader().use { it.readText() }

    suspend fun download(onProgress: suspend (Int) -> Unit) = withContext(Dispatchers.IO) {
        installLock.withLock {
            if (!directory.isDirectory && !directory.mkdirs()) throw IOException("Could not create model storage")
            val missing = graphs.filterNot { it.installed(directory) }
            val bytes = missing.sumOf { it.size }
            if (bytes > directory.usableSpace) throw IOException("Free more space and try the OSOR download again")
            val total = graphs.sumOf { it.size }
            var received = total - bytes
            var percentage = -1
            suspend fun progress(count: Int) {
                received += count
                val next = (received * 100 / total).toInt()
                if (next != percentage) {
                    percentage = next
                    onProgress(next)
                }
            }
            progress(0)
            for ((pack, entries) in missing.groupBy { it.pack }) {
                downloadPack(pack, entries, ::progress)
            }
            for (name in wrappers) {
                val file = File(directory, name)
                context.assets.open("$ASSETS/$name").use { input ->
                    val temporary = File(directory, "$name.part")
                    try {
                        temporary.outputStream().use { input.copyTo(it) }
                        if (!temporary.renameTo(file)) throw IOException("Could not install $name")
                    } finally {
                        temporary.delete()
                    }
                }
            }
            check(installed) { "The OSOR model download is incomplete" }
        }
    }

    private suspend fun downloadPack(pack: Int, entries: List<Graph>, progress: suspend (Int) -> Unit) {
        val connection = URI("$RELEASE/grainlegit-osor-sm8850-$pack.zip").toURL()
            .openConnection() as HttpURLConnection
        connection.connectTimeout = 20_000
        connection.readTimeout = 20_000
        val pending = entries.associateBy { it.name }.toMutableMap()
        val buffer = ByteArray(256 * 1024)
        try {
            if (connection.responseCode != HttpURLConnection.HTTP_OK) {
                throw IOException("OSOR download returned HTTP ${connection.responseCode}")
            }
            ZipInputStream(connection.inputStream.buffered()).use { zip ->
                while (pending.isNotEmpty()) {
                    currentCoroutineContext().ensureActive()
                    val entry = zip.nextEntry ?: throw IOException("An OSOR download is incomplete")
                    val graph = pending.remove(entry.name)
                    if (graph == null) {
                        while (zip.read(buffer) != -1) currentCoroutineContext().ensureActive()
                    } else {
                        val destination = File(directory, graph.name)
                        val temporary = File(directory, "${graph.name}.part")
                        val digest = MessageDigest.getInstance("SHA-256")
                        try {
                            var written = 0L
                            temporary.outputStream().use { output ->
                                while (true) {
                                    currentCoroutineContext().ensureActive()
                                    val count = zip.read(buffer)
                                    if (count == -1) break
                                    written += count
                                    if (written > graph.size) throw IOException("Invalid size for ${graph.name}")
                                    output.write(buffer, 0, count)
                                    digest.update(buffer, 0, count)
                                    progress(count)
                                }
                            }
                            val actual = digest.digest().joinToString("") { "%02x".format(it) }
                            if (written != graph.size || actual != graph.sha256 || !temporary.renameTo(destination)) {
                                throw IOException("Could not verify and install ${graph.name}")
                            }
                        } finally {
                            temporary.delete()
                        }
                    }
                }
            }
        } finally {
            connection.disconnect()
        }
    }

    companion object {
        private const val ASSETS = "models/osor-sm8850"
        private const val RELEASE = "https://github.com/mir/grainlegit/releases/download/v0.6"
        private val installLock = Mutex()
        val supported get() = Build.SOC_MODEL.equals("SM8850", ignoreCase = true)
    }
}

internal class Osor(context: Context, val directory: File) : Inpainter {
    private val start = SystemClock.elapsedRealtimeNanos()
    private val model = OsorModel(directory, File(context.applicationInfo.nativeLibraryDir))
    override val id = "osor-phase2"
    override val label = "OSOR"
    override val size = OsorModel.SIDE
    override val backend = Backend.NPU
    override val loadMs = elapsed(start)
    override var lastMs = 0.0
        private set
    /** Throws when the caller's work is cancelled; checked between graphs. */
    var checkActive: () -> Unit = {}

    fun preload() = model.preload(checkActive)

    override fun inpaint(pixels: IntArray, hole: BooleanArray): IntArray {
        val started = SystemClock.elapsedRealtimeNanos()
        val result = model.erase(pixels, hole, checkActive)
        lastMs = elapsed(started)
        return result
    }

    override fun close() = model.close()

    private fun elapsed(start: Long) = (SystemClock.elapsedRealtimeNanos() - start) / 1e6
}

/**
 * The precompiled 512 px SDXL Phase II pipeline. Graph sessions stay open between removals so only
 * the first one pays for loading them. If the NPU cannot hold every graph at once, the model falls
 * back to loading each graph for its run and closing it afterwards.
 */
private class OsorModel(private val models: File, libraryDir: File) : AutoCloseable {
    private val runtime = OrtEnvironment.getEnvironment()
    private val npu: OrtEpDevice = Qnn.npu(libraryDir)
    private val alphaCumulative: Float
    private val vaeScale: Float
    private val sessions = HashMap<String, OrtSession>()
    private var oneAtATime = false

    init {
        val config = JSONObject(File(models, "pipeline.json").readText())
        alphaCumulative = config.getDouble("alpha_cumulative").toFloat()
        vaeScale = config.getDouble("vae_scale").toFloat()
    }

    /** Open every graph session now, so the next removal only runs them. */
    @Synchronized
    fun preload(checkActive: () -> Unit) {
        for (stage in STAGES) {
            if (oneAtATime) return
            checkActive()
            val start = SystemClock.elapsedRealtime()
            val session = session(stage)
            if (!oneAtATime) Log.i(TAG, "$stage preload=${SystemClock.elapsedRealtime() - start}ms")
            else session.close()
        }
    }

    @Synchronized
    override fun close() = closeSessions()

    @Synchronized
    fun erase(photo: IntArray, hole: BooleanArray, checkActive: () -> Unit): IntArray {
        val area = SIDE * SIDE
        require(photo.size == area && hole.size == area) { "OSOR requires a 512 × 512 image and mask" }
        val plane = LATENT_SIDE * LATENT_SIDE
        val latentCount = 4 * plane
        val image = FloatArray(3 * area)
        for (channel in 0 until 3) {
            val shift = 16 - 8 * channel
            for (i in 0 until area) image[channel * area + i] = ((photo[i] shr shift) and 255) / 127.5f - 1f
        }
        checkActive()
        val moments = run("vae-encoder", mapOf("image" to image)).getValue("moments")
        val zPhoto = FloatArray(latentCount)
        val noised = FloatArray(latentCount)
        val input = FloatArray(9 * plane)
        val random = Random(42)
        val signal = sqrt(alphaCumulative.toDouble()).toFloat()
        val noise = sqrt((1f - alphaCumulative).toDouble()).toFloat()
        for (i in 0 until latentCount) {
            val std = exp(.5 * moments[i + latentCount].toDouble().coerceIn(-30.0, 20.0))
            zPhoto[i] = ((moments[i] + std * random.nextGaussian()) * vaeScale).toFloat()
        }
        for (i in 0 until latentCount) {
            noised[i] = (zPhoto[i] * signal + random.nextGaussian() * noise).toFloat()
            input[i] = noised[i]
            input[i + 5 * plane] = zPhoto[i]
        }
        // Max pooling matches the Phase II input path and preserves thin brush marks.
        for (i in 0 until area) {
            if (hole[i]) input[latentCount + (i / SIDE / 8) * LATENT_SIDE + (i % SIDE / 8)] = 1f
        }
        val values = HashMap<String, FloatArray>()
        values["latent"] = input
        for (name in DENOISER) {
            checkActive()
            values.putAll(run(name, values))
        }
        val result = values.getValue("eps_alpha")
        val refined = FloatArray(latentCount)
        for (i in 0 until latentCount) {
            val a = (1.0 / (1.0 + exp(-result[latentCount + i % plane].toDouble()))).toFloat()
            val clean = (noised[i] - noise * result[i]) / signal
            refined[i] = (clean * a + zPhoto[i] * (1f - a)) / vaeScale
        }
        checkActive()
        val decoded = run("vae-decoder", mapOf("latent" to refined)).getValue("image")
        return IntArray(area) { i ->
            var color = 0xff000000.toInt()
            for (channel in 0 until 3) {
                val value = decoded[channel * area + i]
                check(value.isFinite()) { "OSOR decoded non-finite pixels" }
                val quantized = Math.round(((value + 1f) / 2f).coerceIn(0f, 1f) * 255f)
                color = color or (quantized shl (16 - 8 * channel))
            }
            color
        }
    }

    /**
     * The open session for [stage]. When opening one fails while others are open, the NPU is out of
     * room: close them all and keep loading one graph at a time from then on.
     */
    private fun session(stage: String): OrtSession {
        sessions[stage]?.let { return it }
        val session = try {
            open(stage)
        } catch (error: Exception) {
            if (sessions.isEmpty()) throw error
            Log.w(TAG, "Could not keep $stage loaded with ${sessions.size} other graphs; loading one graph at a time", error)
            closeSessions()
            oneAtATime = true
            return open(stage)
        }
        if (!oneAtATime) sessions[stage] = session
        return session
    }

    private fun open(stage: String): OrtSession {
        val wrapper = File(models, "$stage.onnx")
        check(wrapper.isFile) { "Missing compiled graph $stage" }
        return OrtSession.SessionOptions().use { options ->
            options.setIntraOpNumThreads(4)
            options.addExecutionProvider(listOf(npu), mapOf("backend_type" to "htp", "htp_performance_mode" to "burst"))
            options.addConfigEntry("session.disable_cpu_ep_fallback", "1")
            runtime.createSession(wrapper.absolutePath, options)
        }
    }

    private fun closeSessions() {
        for (session in sessions.values) {
            try {
                session.close()
            } catch (error: Exception) {
                Log.w(TAG, "Could not close an OSOR graph", error)
            }
        }
        sessions.clear()
    }

    private fun run(stage: String, values: Map<String, FloatArray>): Map<String, FloatArray> {
        val start = SystemClock.elapsedRealtime()
        val session = session(stage)
        try {
            val loadedAt = SystemClock.elapsedRealtime()
            val tensors = HashMap<String, OnnxTensor>()
            try {
                for ((name, node) in session.inputInfo) {
                    val data = values[name] ?: throw IllegalStateException("$stage has no input $name")
                    tensors[name] = tensor(data, node.info as TensorInfo)
                }
                val outputs = session.run(tensors).use { inference ->
                    inference.associate { (name, value) ->
                        val buffer = (value as OnnxTensor).floatBuffer
                        name to FloatArray(buffer.remaining()).also(buffer::get)
                    }
                }
                Log.i(TAG, "$stage load=${loadedAt - start}ms run=${SystemClock.elapsedRealtime() - loadedAt}ms")
                return outputs
            } finally {
                tensors.values.forEach(OnnxTensor::close)
            }
        } finally {
            if (oneAtATime) session.close()
        }
    }

    private fun tensor(input: FloatArray, info: TensorInfo): OnnxTensor {
        if (info.type == OnnxJavaType.FLOAT) return OnnxTensor.createTensor(runtime, FloatBuffer.wrap(input), info.shape)
        require(info.type == OnnxJavaType.FLOAT16) { "Unsupported input ${info.type}" }
        val halves = ByteBuffer.allocateDirect(2 * input.size).order(ByteOrder.nativeOrder()).asShortBuffer()
        for (value in input) halves.put(Half.toHalf(value))
        halves.rewind()
        return OnnxTensor.createTensor(runtime, halves, info.shape, OnnxJavaType.FLOAT16)
    }

    companion object {
        const val SIDE = 512
        const val LATENT_SIDE = SIDE / 8
        const val TAG = "GrainlegitOSOR"
        private val DENOISER = listOf(
            "01-down0", "02-down1", "03-down2-0", "04-down2-1", "05-middle",
            "06-up0-0", "07-up0-1", "08-up0-2", "09-up1", "10-output",
        )
        private val STAGES = listOf("vae-encoder") + DENOISER + "vae-decoder"
    }
}
