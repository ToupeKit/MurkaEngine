package com.kbs.murkaengine.editor.ui.export

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.ExportFormat
import com.kbs.murkaengine.editor.export.ExportState
import com.kbs.murkaengine.editor.export.ExportStep

fun ExportStep.label(): Int = when (this) {
    ExportStep.Saving -> R.string.export_step_saving
    ExportStep.Checking -> R.string.export_step_checking
    ExportStep.Key -> R.string.export_step_key
    ExportStep.Packing -> R.string.export_step_packing
    ExportStep.Engine -> R.string.export_step_engine
    ExportStep.Signing -> R.string.export_step_signing
}

/**
 * The progress of a running export (docs/export.md §13.3 step 4): the steps with the current
 * one marked, a progress bar for the steps Rust reports, and Cancel. Not dismissable: it goes
 * away when the export ends (the result sheet follows).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ExportProgressSheet(state: ExportState.Running, onCancel: () -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { it != SheetValue.Hidden })
    ModalBottomSheet(
        onDismissRequest = {},
        sheetState = sheet,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = false, shouldDismissOnClickOutside = false),
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                stringResource(if (state.format == ExportFormat.Aab) R.string.export_aab_progress_title else R.string.export_progress_title),
                style = MaterialTheme.typography.titleLarge,
            )
            val current = state.step.ordinal
            for (step in ExportStep.entries) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    when {
                        step.ordinal < current -> Icon(Icons.Filled.CheckCircle, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                        step.ordinal == current -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                        else -> Spacer(Modifier.size(20.dp))
                    }
                    Spacer(Modifier.size(12.dp))
                    Text(
                        stringResource(step.label()),
                        style = MaterialTheme.typography.bodyLarge,
                        fontWeight = if (step.ordinal == current) FontWeight.SemiBold else FontWeight.Normal,
                        color = if (step.ordinal > current) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
            if (state.step >= ExportStep.Packing) {
                LinearWavyProgressIndicator(progress = { state.permille / 1000f }, modifier = Modifier.fillMaxWidth())
            }
            OutlinedButton(
                onClick = onCancel,
                enabled = !state.cancelling,
                shapes = ButtonDefaults.shapes(),
                modifier = Modifier.align(Alignment.End),
            ) {
                Text(stringResource(if (state.cancelling) R.string.export_cancelling else R.string.action_cancel))
            }
        }
    }
}
