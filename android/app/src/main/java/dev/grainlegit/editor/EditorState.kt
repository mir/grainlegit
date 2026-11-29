package dev.grainlegit.editor

import androidx.compose.runtime.saveable.listSaver
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.IntOffset

internal data class BalanceSample(val point: IntOffset, val color: Color, val gains: List<Float>)

internal sealed interface EditorMode {
    data class Crop(val geometry: Geometry, val tool: Tool = Tool.Straighten) : EditorMode
    data class Curves(val points: List<List<Float>>, val channel: Int = 0) : EditorMode
    data class Balance(val point: IntOffset? = null, val sample: BalanceSample? = null) : EditorMode {
        val sampled get() = sample?.takeIf { it.point == point }
    }
    data class Erase(val session: EraseState) : EditorMode
}

internal sealed interface EditorAction {
    data class Open(val entry: RecentEdit) : EditorAction
    data class Rename(val title: String) : EditorAction
    data object ClosePhoto : EditorAction
    data class SelectPanel(val panel: Panel) : EditorAction
    data class SelectTool(val tool: Tool) : EditorAction
    data class ShowSheet(val sheet: Sheet?) : EditorAction
    data class SetMode(val mode: EditorMode?) : EditorAction
    data class SetCrop(val geometry: Geometry) : EditorAction
    data object ApplyMode : EditorAction
    data class UpdateEdit(val edit: Edit) : EditorAction
    data class CommitEdit(val edit: Edit) : EditorAction
    data class SelectStock(val id: String) : EditorAction
    data object BeginEdit : EditorAction
    data object FinishEdit : EditorAction
    data object Undo : EditorAction
    data object Redo : EditorAction
}

/** Photo edits and tool drafts. The Erase session owns its mask and cancellable work. */
internal data class EditorState(
    val uri: String? = null,
    val title: String = "Photo",
    val seed: Long = 0L,
    val edit: Edit = Edit(),
    val panel: Panel = Panel.Adjust,
    val tool: Tool = Tool.Exposure,
    val sheet: Sheet? = null,
    val mode: EditorMode? = null,
    val undo: List<Edit> = emptyList(),
    val redo: List<Edit> = emptyList(),
    private val gestureStart: Edit? = null,
) {
    fun reduce(action: EditorAction): EditorState = when (action) {
        is EditorAction.Open -> with(action.entry) { EditorState(uri, title, seed, edit) }
        is EditorAction.Rename -> copy(title = action.title)
        EditorAction.ClosePhoto -> copy(uri = null, gestureStart = null, mode = null, sheet = null)
        is EditorAction.SelectPanel -> with(action.panel) {
            copy(panel = this, tool = if (this == Panel.Negative && edit.stock.id != "generic") Tool.StockStrength else defaultTool)
        }
        is EditorAction.SelectTool -> copy(tool = action.tool, mode = when (action.tool) {
            Tool.Curves -> EditorMode.Curves(edit.curves)
            Tool.WhiteBalance -> EditorMode.Balance()
            else -> mode
        })
        is EditorAction.ShowSheet -> copy(sheet = action.sheet)
        is EditorAction.SetMode -> copy(mode = action.mode)
        is EditorAction.SetCrop -> (mode as? EditorMode.Crop)?.let { copy(mode = it.copy(geometry = action.geometry)) } ?: this
        EditorAction.ApplyMode -> applyMode()
        is EditorAction.UpdateEdit -> copy(edit = action.edit)
        is EditorAction.CommitEdit -> commit(action.edit)
        is EditorAction.SelectStock -> commit(edit.withStock(action.id)).copy(tool = Tool.StockStrength, sheet = null)
        EditorAction.BeginEdit -> copy(gestureStart = edit)
        EditorAction.FinishEdit -> {
            val previous = gestureStart
            val finished = copy(gestureStart = null)
            if (previous == null || previous == edit) finished else finished.record(previous)
        }
        EditorAction.Undo -> if (undo.isEmpty()) this else
            copy(edit = undo.last(), undo = undo.dropLast(1), redo = redo + edit, gestureStart = null)
        EditorAction.Redo -> if (redo.isEmpty()) this else
            copy(edit = redo.last(), redo = redo.dropLast(1), undo = (undo + edit).takeLast(60), gestureStart = null)
    }

    private fun applyMode(): EditorState {
        val updated = when (val draft = mode) {
            is EditorMode.Erase -> edit.copy(retouches = draft.session.draft)
            is EditorMode.Crop -> edit.copy(geometry = draft.geometry)
            is EditorMode.Curves -> edit.copy(curves = draft.points)
            is EditorMode.Balance -> edit.copy(balance = draft.sampled?.gains ?: return this)
            null -> return this
        }
        return commit(updated).copy(mode = null)
    }

    private fun commit(updated: Edit) = if (updated == edit) this else record(edit).copy(edit = updated)

    private fun record(previous: Edit) = copy(undo = (undo + previous).takeLast(60), redo = emptyList())

    companion object {
        val saver = listSaver<EditorState, Any>(
            save = { listOf(it.uri.orEmpty(), it.title, it.seed, it.edit.savedSettings(), it.panel.name, it.tool.name) },
            restore = {
                EditorState(
                    uri = (it[0] as String).ifEmpty { null },
                    title = it[1] as String,
                    seed = it[2] as Long,
                    edit = Edit.restore(it[3] as String),
                    panel = Panel.valueOf(it[4] as String),
                    tool = Tool.valueOf(it[5] as String),
                )
            },
        )
    }
}
