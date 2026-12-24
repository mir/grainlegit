package dev.grainlegit.editor

import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect as ScreenRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

@Composable
internal fun EditorToolbar(
    modifier: Modifier, state: EditorState, hasPhoto: Boolean, comparing: Boolean,
    exportProgress: Float?, exportMessage: String?,
    dispatch: (EditorAction) -> Unit, back: () -> Unit, compare: (Boolean) -> Unit,
    apply: () -> Unit, delete: (() -> Unit)?, save: () -> Unit, cancelExport: () -> Unit, share: (() -> Unit)?,
    dismissExportMessage: () -> Unit,
) {
    val mode = state.mode
    val erasing = (mode as? EditorMode.Erase)?.session
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(start = 8.dp, end = 12.dp),
            verticalAlignment = Alignment.CenterVertically) {
            GlassIconButton(if (mode != null) "Cancel" else "Gallery",
                if (mode != null) EditorSymbol.Close else EditorSymbol.Back,
                enabled = exportProgress == null, action = back)
            if (mode != null) {
                if (erasing != null) {
                    GlassIconButton("Undo", EditorSymbol.Undo, erasing.busy == null && erasing.liveStroke == null &&
                        (erasing.canUndoSelection || erasing.draft.isNotEmpty()), action = erasing::undo)
                }
                val heading = when (mode) {
                    is EditorMode.Crop -> "Crop"
                    is EditorMode.Erase -> "Erase"
                    is EditorMode.Curves -> "Curves"
                    is EditorMode.Balance -> "White balance"
                }
                Box(Modifier.weight(1f).padding(start = 4.dp, end = 8.dp)) {
                    Text(heading, Modifier.glassCapsule().padding(horizontal = 14.dp, vertical = 8.dp),
                        style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            } else {
                GlassButtonGroup {
                    GlassGroupButton("Undo", EditorSymbol.Undo, state.undo.isNotEmpty()) { dispatch(EditorAction.Undo) }
                    GlassGroupButton("Redo", EditorSymbol.Redo, state.redo.isNotEmpty()) { dispatch(EditorAction.Redo) }
                }
                Spacer(Modifier.weight(1f))
            }
            if (hasPhoto && (mode == null || erasing != null)) CompareControl(comparing, compare)
            when {
                exportProgress != null -> GlassButton("Cancel export", onClick = cancelExport)
                mode != null -> GlassButton("Apply", prominent = true,
                    enabled = (mode !is EditorMode.Balance || mode.sampled != null) && erasing?.busy == null,
                    onClick = apply)
                else -> {
                    if (delete != null) GlassIconButton("Delete photo", EditorSymbol.Delete, action = delete)
                    GlassIconButton("Save", EditorSymbol.Save, enabled = hasPhoto, prominent = true, action = save)
                }
            }
        }
        if (exportProgress != null) {
            LinearProgressIndicator(progress = { exportProgress }, modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp))
        } else if (exportMessage != null) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
                .glassPanel(20.dp).padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(exportMessage, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                if (share != null) GlassButton("Share", prominent = true, onClick = share)
                TextButton(onClick = dismissExportMessage) { Text(if (share != null) "Done" else "Dismiss") }
            }
        }
    }
}

@Composable
internal fun EditorToolDock(
    state: EditorState, hasPhoto: Boolean, autoGrain: Edit?, dispatch: (EditorAction) -> Unit,
    resetSample: () -> Unit, newEraseSession: () -> EraseState?, remove: () -> Unit,
    modelControls: @Composable () -> Unit,
) {
    when (val mode = state.mode) {
        is EditorMode.Erase -> EraseControls(mode.session, modelControls, remove)
        is EditorMode.Crop -> CropControls(mode.geometry, mode.tool,
            { dispatch(EditorAction.SetMode(mode.copy(tool = it))) },
            { dispatch(EditorAction.SetCrop(it)) },
        ) { dispatch(EditorAction.ShowSheet(Sheet.Ratio)) }
        is EditorMode.Curves -> CurveControls(mode.points, mode.channel,
            { dispatch(EditorAction.SetMode(mode.copy(channel = it))) },
            { dispatch(EditorAction.SetMode(mode.copy(points = it))) },
        ) {
            val reset = mode.points.mapIndexed { index, curve -> if (index == mode.channel) neutralCurve else curve }
            dispatch(EditorAction.SetMode(mode.copy(points = reset)))
        }
        is EditorMode.Balance -> {
            val sample = mode.sampled
            GlassDock {
                Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(if (sample != null) "Tap another area to resample" else "Tap a neutral area in the photo",
                        Modifier.weight(1f).padding(start = 4.dp), style = MaterialTheme.typography.bodySmall)
                    if (sample != null) {
                        Box(Modifier.size(36.dp, 24.dp).background(sample.color, RoundedCornerShape(6.dp)))
                        TextButton(onClick = resetSample) { Text("Reset") }
                    }
                }
            }
        }
        null -> if (hasPhoto) {
            val activeTool = when (state.tool) {
                Tool.Stock, Tool.Format, Tool.Medium -> state.panel.defaultTool
                Tool.StockStrength -> if (state.edit.stock.id == "generic") state.panel.defaultTool else state.tool
                else -> state.tool
            }
            EditControls(state.panel, { dispatch(EditorAction.SelectPanel(it)) },
                activeTool, state.edit, { dispatch(EditorAction.SelectTool(it)) },
                onCrop = { dispatch(EditorAction.SetMode(EditorMode.Crop(state.edit.geometry))) },
                onErase = { newEraseSession()?.let { dispatch(EditorAction.SetMode(EditorMode.Erase(it))) } },
                showSheet = { dispatch(EditorAction.ShowSheet(it)) },
                change = { dispatch(EditorAction.UpdateEdit(it)) },
                start = { dispatch(EditorAction.BeginEdit) },
                finish = { dispatch(EditorAction.FinishEdit) },
                commit = { dispatch(EditorAction.CommitEdit(it)) },
                autoGrain = autoGrain)
        }
    }
}

@Composable
internal fun OsorControls(progress: Int?, error: String?, download: () -> Unit, cancel: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (progress != null) {
            Text("OSOR $progress%", color = muted, style = MaterialTheme.typography.labelMedium)
            LinearProgressIndicator(progress = { progress / 100f }, modifier = Modifier.weight(1f))
            TextButton(onClick = cancel) { Text("Cancel") }
        } else TextButton(onClick = download) {
            Text(if (error == null) "Download OSOR · 4.3 GiB" else "Retry OSOR download")
        }
    }
    if (error != null) Text(error, color = muted, style = MaterialTheme.typography.bodySmall)
}

@Composable
internal fun OsorLicenseDialog(license: String, agree: () -> Unit, dismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("Download OSOR") },
        text = {
            Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState())) {
                Text("OSOR needs about 4.3 GiB of storage. By downloading it, you agree to the model license, including the use restrictions in paragraph 5 and Attachment A.",
                    modifier = Modifier.padding(bottom = 12.dp))
                Text(license, style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = { TextButton(onClick = agree) { Text("Agree & download") } },
        dismissButton = { TextButton(onClick = dismiss) { Text("Cancel") } },
    )
}

@Composable
internal fun PreviewSurface(renderer: Renderer) {
    // A TextureView, unlike a SurfaceView, draws inside the view hierarchy, so the glass controls can refract it.
    AndroidView(modifier = Modifier.fillMaxSize(), factory = { context ->
        TextureView(context).apply {
            surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                private var surface: Surface? = null
                override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
                    val created = Surface(texture)
                    surface = created
                    renderer.surfaceCreated(created)
                    renderer.surfaceChanged(width, height)
                }
                override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) =
                    renderer.surfaceChanged(width, height)
                override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
                    renderer.surfaceDestroyed()
                    surface?.release()
                    surface = null
                    return true
                }
                override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit
            }
        }
    })
}

@Composable
internal fun CropGrid(window: ScreenRect, photoArea: ScreenRect) {
    Canvas(Modifier.fillMaxSize()) {
        val mask = background.copy(alpha = 0.67f)
        fun shade(left: Float, top: Float, width: Float, height: Float) {
            if (width > 0 && height > 0) drawRect(mask, Offset(left, top), Size(width, height))
        }
        shade(photoArea.left, photoArea.top, photoArea.width, window.top - photoArea.top)
        shade(photoArea.left, window.bottom, photoArea.width, photoArea.bottom - window.bottom)
        shade(photoArea.left, window.top, window.left - photoArea.left, window.height)
        shade(window.right, window.top, photoArea.right - window.right, window.height)
        drawRect(ink, window.topLeft, window.size, style = Stroke(1.dp.toPx()))
        val line = ink.copy(alpha = 0.50f)
        for (index in 1..2) {
            val x = window.left + window.width * index / 3
            val y = window.top + window.height * index / 3
            drawLine(line, Offset(x, window.top), Offset(x, window.bottom), 1.dp.toPx())
            drawLine(line, Offset(window.left, y), Offset(window.right, y), 1.dp.toPx())
        }
        val handle = minOf(13.dp.toPx(), window.width / 3, window.height / 3)
        fun corner(point: Offset, horizontal: Float, vertical: Float) {
            drawLine(ink, point, point + Offset(horizontal * handle, 0f), 2.dp.toPx(), StrokeCap.Round)
            drawLine(ink, point, point + Offset(0f, vertical * handle), 2.dp.toPx(), StrokeCap.Round)
        }
        corner(window.topLeft, 1f, 1f)
        corner(window.topRight, -1f, 1f)
        corner(window.bottomLeft, 1f, -1f)
        corner(window.bottomRight, -1f, -1f)
    }
}

@Composable
internal fun SampleTarget(point: Offset) {
    Canvas(Modifier.fillMaxSize()) {
        drawCircle(background.copy(alpha = 0.5f), 14.dp.toPx(), point)
        drawCircle(ink, 14.dp.toPx(), point, style = Stroke(1.5.dp.toPx()))
        val arm = 6.dp.toPx()
        drawLine(ink, point - Offset(arm, 0f), point + Offset(arm, 0f), 1.dp.toPx())
        drawLine(ink, point - Offset(0f, arm), point + Offset(0f, arm), 1.dp.toPx())
    }
}
