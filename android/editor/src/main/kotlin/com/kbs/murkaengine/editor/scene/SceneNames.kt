package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.project.hasNameShape
import com.kbs.murkaengine.editor.project.isScriptName

/**
 * Quick name checks of the dialogs (docs/scene-editor.md §4.5). Rust checks every name again
 * (keywords, built-ins, module-level names of the script) and explains a refusal; these only
 * keep the dialog's button off for names that can never work.
 */
object SceneNames {
    /**
     * An object name the editor may write: a name of letters of any script, digits and `_`
     * that is not a keyword (`Кот`, `Їжак2`), the shape `murka-core`'s `name_problem` accepts
     * (docs/m16.md §3.5).
     */
    fun isValid(name: String): Boolean = isScriptName(name)

    /**
     * A scene name of project.mproj (§9, docs/m16.md §3S.2): letters of any language, digits
     * and `_`, starting with a letter or `_` (`Level1`, `Уровень1`, `Рівень_2`), that also
     * makes a good file name `<name>.murka` (not `Con` or `Nul`). Keywords are fine: a scene
     * name is only ever written in quotes. Expects the [ProjectPaths.nfc] form.
     */
    fun isSceneName(name: String): Boolean =
        hasNameShape(name) && ProjectPaths.newNameProblem("$name.murka") == null
}
