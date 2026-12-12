package com.kbs.murkaengine.editor.ui.workspace

import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.viewinterop.AndroidView
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.code.EditorTheme
import com.kbs.murkaengine.editor.code.MurkaLanguage
import com.kbs.murkaengine.editor.code.TextPositions
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.settings.ThemeMode
import com.kbs.murkaengine.editor.ui.theme.isDark
import com.kbs.murkaengine.editor.workspace.OpenDoc
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import io.github.rosemoe.sora.event.ContentChangeEvent
import io.github.rosemoe.sora.event.SideIconClickEvent
import io.github.rosemoe.sora.lang.EmptyLanguage
import io.github.rosemoe.sora.lang.diagnostic.DiagnosticDetail
import io.github.rosemoe.sora.lang.diagnostic.DiagnosticProvider
import io.github.rosemoe.sora.lang.diagnostic.DiagnosticRegion
import io.github.rosemoe.sora.lang.diagnostic.DiagnosticsContainer
import io.github.rosemoe.sora.lang.styling.ExtraStylesProvider
import io.github.rosemoe.sora.lang.styling.line.LineAnchorStyle
import io.github.rosemoe.sora.lang.styling.line.LineSideIcon
import io.github.rosemoe.sora.widget.CodeEditor
import io.github.rosemoe.sora.widget.component.EditorAutoCompletion
import io.github.rosemoe.sora.widget.component.EditorDiagnosticTooltipWindow
import io.github.rosemoe.sora.widget.schemes.EditorColorScheme
import io.github.rosemoe.sora.widget.style.DiagnosticIndicatorStyle

/**
 * The glue between one Sora [CodeEditor] and the session: which document it shows, its
 * diagnostics (wavy underlines) and the gutter markers of their lines.
 */
private class EditorBinding(val editor: CodeEditor) : DiagnosticProvider, ExtraStylesProvider {
    var doc: OpenDoc? = null
    var diagnostics: List<Diagnostic> = emptyList()

    /** 0-based line -> its diagnostics (for the gutter and marker taps). */
    var byLine: Map<Int, List<Diagnostic>> = emptyMap()
    var errorIcon: Drawable? = null
    var warningIcon: Drawable? = null

    /** Invisible marker of lines without problems: the gutter keeps its marker space always. */
    val blankIcon: Drawable = ColorDrawable(Color.TRANSPARENT)

    fun updateDiagnostics(list: List<Diagnostic>) {
        if (list == diagnostics) return
        diagnostics = list
        byLine = list.filter { it.line > 0 }.groupBy { it.line - 1 }
        editor.invalidateDiagnostics()
        editor.invalidate()
    }

    override fun provideDiagnostics(container: DiagnosticsContainer) {
        val text = editor.text
        var id = 1L
        for (d in diagnostics) {
            val line = d.line - 1
            if (line < 0 || line >= text.lineCount) continue
            val lineText = text.getLineString(line)
            val range = TextPositions.range(lineText, d.col, d.len)
            if (range.isEmpty()) continue
            val start = text.getCharIndex(line, range.first)
            val end = text.getCharIndex(line, range.last + 1)
            val detail = DiagnosticDetail(d.message, d.hints.joinToString("\n"), null, null)
            val severity = if (d.isError) DiagnosticRegion.SEVERITY_ERROR else DiagnosticRegion.SEVERITY_WARNING
            container.addDiagnostic(DiagnosticRegion(start, end, severity, id++, detail))
        }
    }

    override fun getExtraStyles(line: Int, styles: MutableList<LineAnchorStyle>) {
        val list = byLine[line]
        val icon = when {
            list == null -> blankIcon
            list.any { it.isError } -> errorIcon
            else -> warningIcon
        }
        icon?.let { styles += LineSideIcon(line, it) }
    }
}

/**
 * The code editor area: Sora Editor (a View) inside Compose. It shows [doc] (switching
 * documents keeps each one's text, cursor and undo history), MurkaPL colors from the app
 * theme, [diagnostics] as underlines with gutter markers; a tap on a marker calls
 * [onMarker] with that line's messages. [onEditor] hands out the view for undo/redo.
 * [tooltips] false hides the diagnostic tooltip (while something covers the editor).
 */
@Composable
fun CodeEditorView(
    session: WorkspaceSession,
    doc: OpenDoc,
    diagnostics: List<Diagnostic>,
    onMarker: (List<Diagnostic>) -> Unit,
    onChanged: () -> Unit,
    onEditor: (CodeEditor?) -> Unit,
    modifier: Modifier = Modifier,
    tooltips: Boolean = true,
) {
    val settings = LocalAppSettings.current
    val dark = settings.isDark()
    val black = dark && settings.theme == ThemeMode.Black
    val colors = MaterialTheme.colorScheme
    val scheme = remember(colors, dark, black) { EditorTheme.scheme(colors, dark, black) }
    var bindingTick by remember { mutableIntStateOf(0) }
    val holder = remember { arrayOfNulls<EditorBinding>(1) }

    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            val editor = CodeEditor(ctx)
            val binding = EditorBinding(editor)
            holder[0] = binding
            editor.apply {
                typefaceText = Typeface.MONOSPACE
                typefaceLineNumber = Typeface.MONOSPACE
                setTextSize(14f)
                setTabWidth(4)
                isLineNumberEnabled = true
                setPinLineNumber(true)
                setLineNumberMarginLeft(8f * ctx.resources.displayMetrics.density)
                setHighlightCurrentLine(true)
                isWordwrap = false
                setInterceptParentHorizontalScrollIfNeeded(true)
                diagnosticIndicatorStyle = DiagnosticIndicatorStyle.WAVY_LINE
                setEditorLanguage(MurkaLanguage())
                props.autoIndent = settings.autoIndent
                // Decided for M13.2: no autocomplete.
                getComponent(EditorAutoCompletion::class.java).isEnabled = false
                registerDiagnosticProvider(binding)
                registerExtraStylesProvider(binding)
                subscribeAlways(ContentChangeEvent::class.java) { e ->
                    if (e.action != ContentChangeEvent.ACTION_SET_NEW_TEXT) {
                        binding.doc?.let(session::onEdited)
                        onChanged()
                    }
                }
                subscribeAlways(SideIconClickEvent::class.java) { e ->
                    binding.byLine[e.clickedIcon.line]?.let(onMarker)
                }
            }
            onEditor(editor)
            bindingTick++
            editor
        },
        update = { editor ->
            val binding = holder[0] ?: return@AndroidView
            if (editor.colorScheme !== scheme) {
                editor.colorScheme = scheme
                binding.errorIcon = editor.context.getDrawable(R.drawable.ic_marker_error)?.mutate()?.apply {
                    setTint(scheme.getColor(EditorColorScheme.PROBLEM_ERROR))
                }
                binding.warningIcon = editor.context.getDrawable(R.drawable.ic_marker_warning)?.mutate()?.apply {
                    setTint(scheme.getColor(EditorColorScheme.PROBLEM_WARNING))
                }
                scheme.setColor(EditorColorScheme.DIAGNOSTIC_TOOLTIP_BACKGROUND, colors.surfaceContainerHighest.toArgb())
                scheme.setColor(EditorColorScheme.DIAGNOSTIC_TOOLTIP_BRIEF_MSG, colors.onSurface.toArgb())
                scheme.setColor(EditorColorScheme.DIAGNOSTIC_TOOLTIP_DETAILED_MSG, colors.onSurfaceVariant.toArgb())
                scheme.setColor(EditorColorScheme.DIAGNOSTIC_TOOLTIP_ACTION, colors.primary.toArgb())
            }
            // Sora's autoIndent keeps the line's indentation and adds the language's advance;
            // off, Enter starts the new line at the left edge.
            if (editor.props.autoIndent != settings.autoIndent) editor.props.autoIndent = settings.autoIndent
            if (binding.doc !== doc || editor.text !== doc.content) {
                binding.doc = doc
                // Reuses the document's own text model (cursor and undo history stay).
                editor.setText(doc.content, true, null)
                binding.diagnostics = emptyList()
            }
            binding.updateDiagnostics(diagnostics)
            // Sora's diagnostic tooltip is a PopupWindow, drawn above all Compose content
            // (the drawer too): disabled, it is dismissed and does not come back.
            val tooltip = editor.getComponent(EditorDiagnosticTooltipWindow::class.java)
            if (tooltip.isEnabled != tooltips) tooltip.isEnabled = tooltips
        },
        onRelease = { editor ->
            onEditor(null)
            // Detach the shared text model before the view goes, and stop the analysis thread.
            editor.setText("", false, null)
            editor.setEditorLanguage(EmptyLanguage())
            editor.release()
            holder[0] = null
        },
    )

    // Show a place the session asked for (a run error, a console or problem list tap).
    val jump = session.pendingJump
    LaunchedEffect(jump, doc, bindingTick) {
        val j = jump ?: return@LaunchedEffect
        if (j.path != doc.path) return@LaunchedEffect
        val editor = holder[0]?.editor ?: return@LaunchedEffect
        session.pendingJump = null
        editor.post {
            val text = editor.text
            val line = (j.line - 1).coerceIn(0, maxOf(0, text.lineCount - 1))
            val col = TextPositions.utf16Index(text.getLineString(line), j.col.coerceAtLeast(1))
            editor.setSelection(line, col)
            editor.ensureSelectionVisible()
        }
    }
}
