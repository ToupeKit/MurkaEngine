package com.kbs.murkaengine.editor.ui.export

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.KeyEntry
import com.kbs.murkaengine.editor.export.KeyRegistry
import com.kbs.murkaengine.editor.export.exportError
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.launch

/** The rules of the Create key form (JVM-tested). */
object CreateKeyRules {
    enum class PasswordProblem { None, TooShort, AgainEmpty, Mismatch }

    fun passwordProblem(password: CharSequence, again: CharSequence): PasswordProblem = when {
        password.length < KeyRegistry.MIN_PASSWORD -> PasswordProblem.TooShort
        again.isEmpty() -> PasswordProblem.AgainEmpty
        password.length != again.length || password.indices.any { password[it] != again[it] } -> PasswordProblem.Mismatch
        else -> PasswordProblem.None
    }

    fun canCreate(name: String, alias: String, password: CharSequence, again: CharSequence): Boolean =
        name.isNotBlank() && KeyRegistry.isValidAlias(alias) && passwordProblem(password, again) == PasswordProblem.None
}

/**
 * "Create key" (docs/export.md §11.2): the owner's name, the key name (alias, default
 * `game`) and the password twice. The key is made in the app scope (seconds on a slow phone),
 * becomes the project's key and its password is kept for the session; [onCreated] gets it.
 * Two columns on wide windows (landscape phones), one otherwise.
 */
@Composable
fun CreateKeyDialog(app: EditorApplication, onCreated: (KeyEntry) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf("") }
    var alias by rememberSaveable { mutableStateOf(KeyRegistry.DEFAULT_KEY_ALIAS) }
    val password = rememberPasswordState()
    val again = rememberPasswordState()
    var touched by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val aliasValid = KeyRegistry.isValidAlias(alias)
    val problem = CreateKeyRules.passwordProblem(password.text, again.text)
    val canCreate = !busy && CreateKeyRules.canCreate(name, alias, password.text, again.text)

    fun create() {
        if (!canCreate) {
            touched = true
            return
        }
        val chars = password.takeChars()
        again.clearAndWipe()
        busy = true
        error = null
        val owner = name.trim()
        val keyAlias = alias
        // The app scope: a rotation in the middle must not lose a key that is being made.
        app.appScope.launch {
            app.exports.createKey(owner, keyAlias, chars).fold(
                onSuccess = {
                    busy = false
                    onCreated(it)
                },
                onFailure = {
                    busy = false
                    val e = it.exportError()
                    error = (listOf(e.message) + e.hints).joinToString("\n")
                },
            )
        }
    }

    AlertDialog(
        onDismissRequest = { if (!busy) onDismiss() },
        icon = { Icon(icon(R.drawable.ic_key), null) },
        title = { Text(stringResource(R.string.key_create_title)) },
        modifier = Modifier.widthIn(max = 760.dp).fillMaxWidth(0.94f),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        text = {
            BoxWithConstraints {
                val wide = maxWidth >= 560.dp
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.key_create_text), style = MaterialTheme.typography.bodyMedium)
                    val names: @Composable (Modifier) -> Unit = { m ->
                        Column(m, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = name,
                                onValueChange = { name = it.replace("\n", "") },
                                label = { Text(stringResource(R.string.key_create_name)) },
                                singleLine = true,
                                isError = touched && name.isBlank(),
                                enabled = !busy,
                                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Next),
                                modifier = Modifier.fillMaxWidth(),
                            )
                            OutlinedTextField(
                                value = alias,
                                onValueChange = { alias = it.replace("\n", "").trim() },
                                label = { Text(stringResource(R.string.key_create_alias)) },
                                singleLine = true,
                                isError = !aliasValid,
                                enabled = !busy,
                                supportingText = if (!aliasValid) {
                                    { Text(stringResource(R.string.key_create_alias_error)) }
                                } else {
                                    null
                                },
                                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                    val passwords: @Composable (Modifier) -> Unit = { m ->
                        Column(m, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            val short = problem == CreateKeyRules.PasswordProblem.TooShort
                            PasswordField(
                                password,
                                stringResource(R.string.key_create_password),
                                isError = touched && short,
                                supporting = stringResource(R.string.key_create_password_short),
                                last = false,
                            )
                            // A wrong repeat shows while typing; an empty one after Create was pressed.
                            val againError = when {
                                problem == CreateKeyRules.PasswordProblem.Mismatch ->
                                    stringResource(R.string.key_create_password_mismatch)
                                problem == CreateKeyRules.PasswordProblem.AgainEmpty && touched ->
                                    stringResource(R.string.key_create_password_again_empty)
                                else -> null
                            }
                            PasswordField(
                                again,
                                stringResource(R.string.key_create_password_again),
                                isError = againError != null,
                                supporting = againError,
                            )
                        }
                    }
                    if (wide) {
                        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            names(Modifier.weight(1f))
                            passwords(Modifier.weight(1f))
                        }
                    } else {
                        names(Modifier.fillMaxWidth())
                        passwords(Modifier.fillMaxWidth())
                    }
                    if (busy) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            CircularProgressIndicator(Modifier.size(24.dp))
                            Text(stringResource(R.string.key_create_working), style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    error?.let {
                        Text(stringResource(R.string.key_create_failed, it), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = ::create, enabled = !busy) { Text(stringResource(R.string.action_create)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !busy) { Text(stringResource(R.string.action_cancel)) }
        },
    )
}

private fun androidx.compose.foundation.text.input.TextFieldState.clearAndWipe() {
    takeChars().fill('\u0000')
}

/** Right after a key is made: save a backup copy (docs/export.md §11.2). */
@Composable
fun KeyBackupDialog(key: KeyEntry, onSave: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(icon(R.drawable.ic_key), null) },
        title = { Text(stringResource(R.string.key_backup_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.key_backup_text))
                Text(
                    stringResource(R.string.keys_valid_until, key.alias, key.shortFingerprint, key.notAfter),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = { TextButton(onClick = onSave) { Text(stringResource(R.string.keys_save_copy)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.key_backup_later)) } },
    )
}
