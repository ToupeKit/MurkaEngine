package com.kbs.murkaengine.editor.ui.export

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.editableText
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.KeyPasswords
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.launch

/**
 * A password field state that is never saved: `rememberTextFieldState` would use
 * `rememberSaveable`, which may put the password into the saved-instance Bundle on disk
 * (docs/export.md §11.3). The text is cleared when the field leaves the screen.
 */
@Composable
fun rememberPasswordState(): TextFieldState {
    val state = remember { TextFieldState() }
    DisposableEffect(state) { onDispose { state.clearText() } }
    return state
}

/** The typed characters as a [CharArray] (no String copy is made), then the field is emptied. */
fun TextFieldState.takeChars(): CharArray {
    val t = text
    val chars = CharArray(t.length) { t[it] }
    clearText()
    return chars
}

/**
 * The text a hidden password shows to accessibility services: one bullet per character, like
 * a View password field (TalkBack: "password, N characters"; never the typed text).
 */
fun obfuscatedForAccessibility(length: Int): String = PASSWORD_BULLET.toString().repeat(length)

private const val PASSWORD_BULLET = '\u2022'

/**
 * A password field with a show/hide button, no autocorrect, password keyboard.
 *
 * Compose's secure field marks its node as a password but puts the real text into the node's
 * `EditableText`, which accessibility services and UI dumps read even while the screen shows
 * dots. The outer semantics here replace it with bullets of the same length (an outer
 * modifier's semantics are applied after the inner text field's, so they win). Shown
 * passwords (the eye button) expose the text, like a View password field does.
 */
@Composable
fun PasswordField(state: TextFieldState, label: String, modifier: Modifier = Modifier, isError: Boolean = false, supporting: String? = null, last: Boolean = true) {
    var visible by remember { mutableStateOf(false) }
    val length = state.text.length
    OutlinedSecureTextField(
        state = state,
        label = { Text(label) },
        isError = isError,
        supportingText = supporting?.let { s -> { Text(s) } },
        textObfuscationMode = if (visible) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped,
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Password,
            autoCorrectEnabled = false,
            imeAction = if (last) ImeAction.Done else ImeAction.Next,
        ),
        trailingIcon = {
            IconButton(onClick = { visible = !visible }) {
                Icon(
                    icon(if (visible) R.drawable.ic_visibility_off else R.drawable.ic_visibility),
                    contentDescription = stringResource(if (visible) R.string.password_hide else R.string.password_show),
                    modifier = Modifier.size(20.dp),
                )
            }
        },
        modifier = modifier
            .fillMaxWidth()
            .semantics {
                if (!visible) editableText = AnnotatedString(obfuscatedForAccessibility(length))
            },
    )
}

/**
 * Asks a key's password (docs/export.md §11.3). [askKeyPassword] adds the key password field
 * (JKS keys with their own password). [onConfirm] gets the passwords (it owns and wipes them)
 * and answers an error to show, or null when done.
 */
@Composable
fun PasswordDialog(
    keyName: String,
    askKeyPassword: Boolean,
    onConfirm: suspend (KeyPasswords) -> String?,
    onDismiss: () -> Unit,
    initialError: String? = null,
) {
    val scope = rememberCoroutineScope()
    val store = rememberPasswordState()
    val key = rememberPasswordState()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf(initialError) }
    val valid = store.text.isNotEmpty() && (!askKeyPassword || key.text.isNotEmpty())

    fun confirm() {
        if (!valid || busy) return
        val passwords = KeyPasswords(store.takeChars(), if (askKeyPassword) key.takeChars() else null)
        busy = true
        error = null
        scope.launch {
            error = onConfirm(passwords)
            busy = false
        }
    }

    AlertDialog(
        onDismissRequest = { if (!busy) onDismiss() },
        icon = { Icon(icon(R.drawable.ic_key), null) },
        title = { Text(stringResource(R.string.password_title)) },
        modifier = Modifier.widthIn(max = 560.dp),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.password_text, keyName))
                if (askKeyPassword) Text(stringResource(R.string.password_key_text, keyName))
                PasswordField(store, stringResource(R.string.password_field), isError = error != null, last = !askKeyPassword)
                if (askKeyPassword) PasswordField(key, stringResource(R.string.password_key_field), isError = error != null)
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
                if (busy) CircularProgressIndicator(Modifier.size(24.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = ::confirm, enabled = valid && !busy) { Text(stringResource(R.string.action_ok)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !busy) { Text(stringResource(R.string.action_cancel)) }
        },
    )
}
