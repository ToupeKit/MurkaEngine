package com.kbs.murkaengine.editor.ui.workspace

import android.graphics.Typeface
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.engine.CheckResult
import com.kbs.murkaengine.editor.engine.ConsoleKind
import com.kbs.murkaengine.editor.engine.ConsoleLine
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.engine.ErrorReport
import com.kbs.murkaengine.editor.engine.RunOutput
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon

@Composable
private fun consoleColor(kind: ConsoleKind): Color = when (kind) {
    ConsoleKind.Print -> MaterialTheme.colorScheme.onSurface
    ConsoleKind.Info -> MaterialTheme.colorScheme.onSurfaceVariant
    ConsoleKind.Warning -> MaterialTheme.colorScheme.tertiary
    ConsoleKind.Error -> MaterialTheme.colorScheme.error
}

/** The console of the last run (docs/editor-ui.md): print output and engine messages. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConsoleSheet(
    output: RunOutput?,
    onJump: (String, Int) -> Unit,
    onCopy: () -> Unit,
    onClear: () -> Unit,
    onDismiss: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.85f)) {
            Row(Modifier.fillMaxWidth().padding(start = 24.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.console_title),
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.weight(1f).semantics { heading() },
                )
                TooltipIconButton(stringResource(R.string.console_copy), onClick = onCopy, enabled = output != null) {
                    Icon(icon(R.drawable.ic_copy), null)
                }
                TooltipIconButton(stringResource(R.string.console_clear), onClick = onClear, enabled = output != null) {
                    Icon(Icons.Filled.Delete, null)
                }
            }
            val lines = output?.lines.orEmpty()
            val error = output?.error
            if (lines.isEmpty() && error == null) {
                Text(
                    stringResource(R.string.console_empty),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(24.dp),
                )
            } else {
                val state = rememberLazyListState()
                // The newest lines matter most: start at the end.
                LaunchedEffect(lines.size) { if (lines.isNotEmpty()) state.scrollToItem(lines.size) }
                SelectionContainer(Modifier.weight(1f)) {
                    LazyColumn(state = state, modifier = Modifier.fillMaxWidth()) {
                        items(lines) { line -> ConsoleRow(line, onJump) }
                        if (error != null) item { ErrorCard(error, onJump) }
                        item { Spacer(Modifier.height(24.dp)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ConsoleRow(line: ConsoleLine, onJump: (String, Int) -> Unit) {
    val file = line.file
    Text(
        line.text.ifEmpty { " " },
        style = MaterialTheme.typography.bodySmall,
        fontFamily = Mono,
        color = consoleColor(line.kind),
        modifier = Modifier
            .then(if (file != null) Modifier.clickable { onJump(file, line.line) } else Modifier)
            .padding(horizontal = 24.dp, vertical = 1.dp),
    )
}

/**
 * The platform monospace typeface. Compose's FontFamily.Monospace is replaced by the system
 * font on some Samsung phones, which breaks the `^^^^` markers under code lines.
 */
private val Mono = FontFamily(Typeface.MONOSPACE)

@Composable
private fun ErrorCard(error: ErrorReport, onJump: (String, Int) -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHighest),
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                stringResource(R.string.console_error_title),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.error,
            )
            Text(
                error.message,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (error.file.isNotEmpty() && error.line > 0) {
                FilledTonalButton(onClick = { onJump(error.file, error.line) }) {
                    Text(stringResource(R.string.diag_location, error.file, error.line))
                }
            }
        }
    }
}

/** All problems of the project from the last check; a tap opens the place. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProblemsSheet(result: CheckResult, onOpen: (Diagnostic) -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.7f)) {
            Text(
                stringResource(R.string.problems_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp).semantics { heading() },
            )
            result.failure?.let {
                Text(
                    stringResource(R.string.problems_failed, it),
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
            if (result.diagnostics.isEmpty() && result.failure == null) {
                Text(
                    stringResource(R.string.workspace_problems_none),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(24.dp),
                )
            }
            LazyColumn(Modifier.weight(1f)) {
                items(result.diagnostics) { d ->
                    DiagnosticItem(d, Modifier.clickable(enabled = d.file.isNotEmpty() && d.line > 0) { onOpen(d) })
                    HorizontalDivider(Modifier.padding(horizontal = 24.dp))
                }
                item { Spacer(Modifier.height(24.dp)) }
            }
        }
    }
}

/** The full messages of one line (a tap on a gutter marker), with their hints. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DiagnosticSheet(diagnostics: List<Diagnostic>, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        SelectionContainer {
            LazyColumn(Modifier.fillMaxWidth()) {
                items(diagnostics) { d -> DiagnosticItem(d, Modifier, full = true) }
                item {
                    Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.End) {
                        TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_back)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun DiagnosticItem(d: Diagnostic, modifier: Modifier, full: Boolean = false) {
    Column(modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(
                if (d.isError) icon(R.drawable.ic_marker_error) else rememberVectorPainter(Icons.Filled.Warning),
                null,
                Modifier.size(18.dp),
                tint = if (d.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.tertiary,
            )
            Spacer(Modifier.size(8.dp))
            Text(
                stringResource(if (d.isError) R.string.diag_error else R.string.diag_warning) + " · " + when {
                    d.file.isEmpty() -> stringResource(R.string.diag_project)
                    d.col > 0 -> stringResource(R.string.diag_location_col, d.file, d.line, d.col)
                    else -> stringResource(R.string.diag_location, d.file, d.line)
                },
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Text(d.message, style = MaterialTheme.typography.bodyLarge)
        val extra = if (full) d.hints + d.notes else d.hints.take(1)
        if (extra.isNotEmpty()) {
            Text(
                extra.joinToString("\n"),
                style = MaterialTheme.typography.bodySmall,
                fontFamily = Mono,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
