package dev.grainlegit.editor

import org.json.JSONArray
import org.json.JSONObject

/** Packed float settings shared with Rust's AndroidEdit. Saved edits use Edit.savedSettings. */
internal class NativeEdit private constructor(internal val packed: FloatArray) {
    fun filmMetadata(): JSONObject = JSONObject().apply {
        var offset = 0
        for (field in FilmField.entries) {
            val value = when (field) {
                FilmField.PrintMedium, FilmField.NegativeStock -> packed[offset].toInt()
                FilmField.LayerSize, FilmField.PrintLights ->
                    JSONArray(List(field.defaults.size) { packed[offset + it].toDouble() })
                else -> packed[offset].toDouble()
            }
            put(field.key, value)
            offset += field.defaults.size
        }
    }

    fun withoutGrain() = NativeEdit(packed.copyOf().apply { this[0] = 0f })

    companion object {
        fun from(edit: Edit, stockIndex: Int): NativeEdit = with(edit) {
            val printing = medium != 0
            val aperture = get(Tool.LensAperture)
            val glow = get(Tool.LensGlow)
            val film = floatArrayOf(
                get(Tool.Grain), get(Tool.GrainSize), get(Tool.GrainLoad),
                if (useCoarseProfile) -1f else get(Tool.CoarseFraction),
                get(Tool.RedCloudSize), get(Tool.GreenCloudSize), get(Tool.BlueCloudSize),
                formatWidths[format], get(Tool.CameraExposure), get(Tool.Development),
                if (printing) get(Tool.Enlargement) else 6f,
                if (printing) get(Tool.EnlargerBlur) else 0f,
                if (printing) get(Tool.PrintExposure) else 0f,
                if (printing) get(Tool.Cyan) else 0f,
                if (printing) get(Tool.Magenta) else 0f,
                if (printing) get(Tool.Yellow) else 0f,
                if (printing) get(Tool.PrintGrain) else 1f,
                get(Tool.ScanBlur), get(Tool.Aperture), get(Tool.GrainColour),
                get(Tool.GrainStrength), get(Tool.GrainTone), get(Tool.StockStrength),
                medium.toFloat(), stockIndex.toFloat(),
            )
            val adjustments = floatArrayOf(
                get(Tool.Exposure), get(Tool.Brightness), get(Tool.Highlights), get(Tool.Shadows),
                get(Tool.Contrast), get(Tool.Whites), get(Tool.Blacks), get(Tool.Sharpen),
                get(Tool.Temperature), get(Tool.Tint), get(Tool.Saturation), get(Tool.Vibrance),
                balance[0], balance[1], balance[2], 1f,
            )
            val curvePoints = FloatArray(20) { curves[it % 4][it / 4] }
            val lens = if (aperture < Tool.LensAperture.max || glow > 0f) {
                floatArrayOf(aperture, get(Tool.LensVignette), glow, get(Tool.LensHaze),
                    get(Tool.LensSoftness), get(Tool.LensWarmth), get(Tool.LensSaturation), get(Tool.LensGhosts))
            } else neutralLens()
            NativeEdit(film + adjustments + curvePoints + lens)
        }

        fun fromFilmMetadata(film: JSONObject): NativeEdit {
            val settings = FloatArray(FilmField.entries.sumOf { it.defaults.size })
            var offset = 0
            for (field in FilmField.entries) {
                if (field.defaults.size == 1) {
                    settings[offset] = if (film.has(field.key)) film.getDouble(field.key).toFloat() else field.defaults[0]
                } else {
                    val array = if (film.has(field.key)) film.getJSONArray(field.key) else null
                    for (i in field.defaults.indices) {
                        settings[offset + i] = array?.getDouble(i)?.toFloat() ?: field.defaults[i]
                    }
                }
                offset += field.defaults.size
            }
            val adjustments = FloatArray(16) { if (it >= 12) 1f else 0f }
            val curves = FloatArray(20) { (it / 4) / 4f }
            return NativeEdit(settings + adjustments + curves + neutralLens())
        }

        private fun neutralLens() = floatArrayOf(5.6f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
    }
}

/** The film block and its existing JPEG XMP keys, with defaults for older exports. */
private enum class FilmField(val key: String, vararg val defaults: Float) {
    Grain("grain", 1f),
    GrainSize("grain_size", 1f),
    GrainLoad("grain_load", 1f),
    CoarseFraction("coarse_fraction", -1f),
    LayerSize("layer_size", 1f, 1f, 1f),
    NegativeWidth("negative_width", 36f),
    Exposure("exposure", 0f),
    Development("development", 0f),
    Enlargement("enlargement", 6f),
    EnlargerBlur("enlarger_blur", 0f),
    PrintExposure("print_exposure", 0f),
    PrintLights("print_lights", 0f, 0f, 0f),
    PrintGrain("print_grain", 1f),
    ScanBlur("scan_blur", 0f),
    ScanAperture("scan_aperture", 1f),
    GrainColour("grain_colour", 1f),
    GrainStrength("grain_strength", 1f),
    GrainTone("grain_tone", 0f),
    StockStrength("stock_strength", 1f),
    PrintMedium("print_medium", 0f),
    NegativeStock("negative_stock", 0f),
}
