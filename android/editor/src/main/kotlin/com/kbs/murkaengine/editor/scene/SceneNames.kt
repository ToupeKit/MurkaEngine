package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.isPlainName

/**
 * Quick name checks of the dialogs (docs/scene-editor.md §4.5). Rust checks every name again
 * (keywords, built-ins, module-level names of the script) and explains a refusal; these only
 * keep the dialog's button off for names that can never work.
 */
object SceneNames {
    private val IDENT = Regex("[A-Za-z_][A-Za-z0-9_]*")

    /** An object name the editor may write: an identifier that is not a keyword. */
    fun isValid(name: String): Boolean = isPlainName(name)

    /** A scene name of project.mproj (§9). */
    fun isSceneName(name: String): Boolean = IDENT.matches(name)
}
