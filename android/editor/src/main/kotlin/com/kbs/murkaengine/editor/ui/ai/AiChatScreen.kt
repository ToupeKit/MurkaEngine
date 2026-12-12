package com.kbs.murkaengine.editor.ui.ai

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.components.ContentMaxWidth
import com.kbs.murkaengine.editor.ui.components.Placeholder
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.icon

/** The AI assistant chat: a placeholder until a local model exists (docs/editor-ui.md). */
@Composable
fun AiChatScreen(nav: Navigator) {
    ScreenScaffold(title = stringResource(R.string.ai_title), onBack = nav::back) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            Box(Modifier.weight(1f)) {
                Placeholder(
                    padding = PaddingValues(0.dp),
                    iconPainter = icon(R.drawable.ic_sparkle),
                    title = stringResource(R.string.ai_soon_title),
                    text = stringResource(R.string.ai_soon_text),
                )
            }
            Box(
                Modifier
                    .fillMaxWidth()
                    .windowInsetsPadding(WindowInsets.navigationBars)
                    .imePadding()
                    .padding(16.dp),
                contentAlignment = Alignment.Center,
            ) {
                OutlinedTextField(
                    value = "",
                    onValueChange = {},
                    enabled = false,
                    placeholder = { Text(stringResource(R.string.ai_input_disabled)) },
                    trailingIcon = { Icon(Icons.AutoMirrored.Filled.Send, null) },
                    shape = MaterialTheme.shapes.extraLarge,
                    modifier = Modifier.widthIn(max = ContentMaxWidth).fillMaxWidth(),
                )
            }
        }
    }
}
