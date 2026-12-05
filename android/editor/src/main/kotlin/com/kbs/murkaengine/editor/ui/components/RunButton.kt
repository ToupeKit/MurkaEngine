package com.kbs.murkaengine.editor.ui.components

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R

/**
 * The Run button of the code, scene and collision editors (docs/collision-editor.md §9): a
 * tap runs the game as always; a long press opens Run / Run with collision outlines.
 * [onRun] gets true for the run with outlines. The choice is not remembered.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun RunButton(onRun: (outlines: Boolean) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    var menu by remember { mutableStateOf(false) }
    val label = stringResource(R.string.run_long_press)
    Box(modifier) {
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
            modifier = Modifier
                .size(40.dp)
                .clip(CircleShape)
                .alpha(if (enabled) 1f else 0.38f)
                .combinedClickable(
                    enabled = enabled,
                    role = Role.Button,
                    onLongClickLabel = stringResource(R.string.run_with_outlines),
                    onClick = { onRun(false) },
                    onLongClick = { menu = true },
                )
                .semantics { contentDescription = label },
        ) {
            Box(contentAlignment = Alignment.Center) { Icon(Icons.Filled.PlayArrow, null) }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.run_normal)) },
                leadingIcon = { Icon(Icons.Filled.PlayArrow, null) },
                onClick = {
                    menu = false
                    onRun(false)
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.run_with_outlines)) },
                leadingIcon = { Icon(icon(R.drawable.ic_shapes), null) },
                onClick = {
                    menu = false
                    onRun(true)
                },
            )
        }
    }
}
