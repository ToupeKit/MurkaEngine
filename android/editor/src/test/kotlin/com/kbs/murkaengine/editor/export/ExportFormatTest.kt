package com.kbs.murkaengine.editor.export

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** App bundle export (docs/export.md §16, E9): the dialog's rules, the request, the answer. */
class ExportFormatTest {
    @Test
    fun formats() {
        assertTrue(ExportFormat.Apk.installable)
        assertFalse(ExportFormat.Aab.installable)
        assertEquals("aab", ExportFormat.Aab.extension)
        assertEquals("application/vnd.android.package-archive", ExportFormat.Apk.mime)
        assertEquals(ExportFormat.Aab, ExportFormat.fromName("Aab"))
        assertEquals(ExportFormat.Aab, ExportFormat.fromName("aab"))
        assertEquals(ExportFormat.Apk, ExportFormat.fromName("Apk"))
        assertNull(ExportFormat.fromName(null))
        assertNull(ExportFormat.fromName("zip"))
    }

    @Test
    fun aabDialogNotes() {
        // A bundle is never installed here: armeabi-v7a alone only gets Google Play's 64-bit note.
        assertEquals(AbiNote.Armv7Only, ExportDialogRules.note(AbiChoice.Armv7, phoneRuns32Bit = false, format = ExportFormat.Aab))
        assertEquals(AbiNote.Armv7Only, ExportDialogRules.note(AbiChoice.Armv7, phoneRuns32Bit = true, format = ExportFormat.Aab))
        assertEquals(AbiNote.Armv7NotThisPhone, ExportDialogRules.note(AbiChoice.Armv7, phoneRuns32Bit = false, format = ExportFormat.Apk))
        assertEquals(AbiNote.None, ExportDialogRules.note(AbiChoice.Both, phoneRuns32Bit = false, format = ExportFormat.Aab))
        // The default key note: only for bundles without an own key.
        assertTrue(ExportDialogRules.defaultKeyNote(ExportFormat.Aab, ownKey = false))
        assertFalse(ExportDialogRules.defaultKeyNote(ExportFormat.Aab, ownKey = true))
        assertFalse(ExportDialogRules.defaultKeyNote(ExportFormat.Apk, ownKey = false))
    }

    @Test
    fun requestNamesTheFormat() {
        fun write(format: ExportFormat) = ExportRequest.write(
            File("/p"), File("/cache/template/player-aab-kit.zip"), listOf("/base.apk"), listOf(ARM64),
            File("/k.p12"), null, File("/o"), defaultKey = true, format = format,
        )
        assertTrue(write(ExportFormat.Aab).endsWith("defaultKey = true\nformat = \"aab\"\n"))
        // APK requests stay as they were before app bundles.
        assertFalse(write(ExportFormat.Apk).contains("format"))
    }

    @Test
    fun answerNamesTheFormat() {
        val ok = """{"ok":true,"output":"/c/Cat-1.0.aab","format":"aab","size":9,"package":"com.x.cat","name":"Cat","versionName":"1.0","versionCode":3,"abis":["arm64-v8a"],"certSha256":"aa","warnings":["w"],"warningKinds":["no64Bit"]}"""
        val r = ExportAnswers.parseExport(ok).getOrThrow()
        assertEquals(ExportFormat.Aab, r.format)
        assertEquals(WarningText.No64Bit, WarningText.of(r.warnings.single(), r.packageName))
        // An answer without a format (an older engine) is an APK.
        val old = ExportAnswers.parseExport(ok.replace(""""format":"aab",""", "")).getOrThrow()
        assertEquals(ExportFormat.Apk, old.format)
    }
}
