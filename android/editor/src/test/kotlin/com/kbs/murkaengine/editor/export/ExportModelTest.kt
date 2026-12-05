package com.kbs.murkaengine.editor.export

import android.content.pm.PackageInstaller
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExportModelTest {
    private val both = setOf(ARM64, ARMV7)

    @Test
    fun abiChoices() {
        assertTrue(ExportDialogRules.enabled(AbiChoice.Both, both))
        assertFalse(ExportDialogRules.enabled(AbiChoice.Both, setOf(ARM64)))
        assertTrue(ExportDialogRules.enabled(AbiChoice.Arm64, setOf(ARM64)))
        assertEquals(AbiChoice.Both, ExportDialogRules.initial(null, both))
        assertEquals(AbiChoice.Armv7, ExportDialogRules.initial(AbiChoice.Armv7, both))
        assertEquals(AbiChoice.Arm64, ExportDialogRules.initial(AbiChoice.Both, setOf(ARM64)))
        assertEquals(AbiChoice.Armv7, ExportDialogRules.initial(null, setOf(ARMV7)))
        assertEquals(AbiChoice.Arm64, ExportDialogRules.initial(null, emptySet()))
        assertEquals(AbiChoice.Armv7, AbiChoice.fromName("Armv7"))
        assertEquals(null, AbiChoice.fromName("x"))
    }

    @Test
    fun abiNotes() {
        assertEquals(AbiNote.None, ExportDialogRules.note(AbiChoice.Both, false))
        assertEquals(AbiNote.None, ExportDialogRules.note(AbiChoice.Arm64, true))
        assertEquals(AbiNote.Armv7Only, ExportDialogRules.note(AbiChoice.Armv7, true))
        assertEquals(AbiNote.Armv7NotThisPhone, ExportDialogRules.note(AbiChoice.Armv7, false))
    }

    @Test
    fun abisOfTheEditorApk() {
        val names = sequenceOf("lib/arm64-v8a/libmurka.so", "lib/arm64-v8a/libother.so", "lib/x86_64/libmurka.so", "classes.dex")
        assertEquals(setOf(ARM64), ExportDialogRules.abisIn(names))
    }

    @Test
    fun request() {
        val text = ExportRequest.write(
            project = File("/data/p \"q\""),
            template = File("/cache/t.apk"),
            libs = listOf("/lib/a"),
            abis = listOf(ARM64, ARMV7),
            key = File("/keys/k.p12"),
            alias = "game",
            outputDir = File("/cache/export/x"),
            defaultKey = false,
        )
        assertTrue(text.startsWith("mexport 1\n"))
        assertTrue(text, text.contains("project = \"/data/p \\\"q\\\"\"\n"))
        assertTrue(text, text.contains("abis = [\"arm64-v8a\", \"armeabi-v7a\"]\n") || text.contains("abis = [\"arm64-v8a\",\"armeabi-v7a\"]\n"))
        assertTrue(text, text.contains("alias = \"game\"\n"))
        assertTrue(text, text.contains("defaultKey = false\n"))
        val noAlias = ExportRequest.write(File("/p"), File("/t"), emptyList(), listOf(ARM64), File("/k"), null, File("/o"), true)
        assertFalse(noAlias.contains("alias"))
        assertTrue(noAlias.contains("defaultKey = true\n"))
    }

    @Test
    fun exportAnswers() {
        val ok = """{"ok":true,"output":"/c/Cat-1.0.apk","size":1234,"package":"com.x.cat","name":"Cat","versionName":"1.0","versionCode":3,"abis":["arm64-v8a"],"certSha256":"aa","warnings":["w"]}"""
        val r = ExportAnswers.parseExport(ok).getOrThrow()
        assertEquals(File("/c/Cat-1.0.apk"), r.file)
        assertEquals(1234L, r.size)
        assertEquals("com.x.cat", r.packageName)
        assertEquals(3L, r.versionCode)
        // An older engine sends no kinds: the text stays, the kind is empty.
        assertEquals(listOf(ExportWarning("", "w")), r.warnings)
        val kinds = ExportAnswers.parseExport(
            ok.replace(""""warnings":["w"]""", """"warnings":["a","b"],"warningKinds":["examplePackage","noIcon"]"""),
        ).getOrThrow()
        assertEquals(listOf(ExportWarning("examplePackage", "a"), ExportWarning("noIcon", "b")), kinds.warnings)
        val err = ExportAnswers.parseExport("""{"ok":false,"kind":"aliasNotFound","message":"m","hints":[],"aliases":["a","b"]}""")
            .exceptionOrNull()!!.exportError()
        assertEquals("aliasNotFound", err.kind)
        assertEquals(listOf("a", "b"), err.aliases)
        assertTrue(ExportError("cancelled", "").cancelled)
        assertTrue(ExportError("keyPasswordNeeded", "").keyPasswordNeeded)
        assertEquals("io", RuntimeException("boom").exportError().kind)
    }

    @Test
    fun warningTexts() {
        // The editor's own wording for the kinds it knows (the CLI's texts point at project.mproj).
        assertEquals(WarningText.NoIcon, WarningText.of(ExportWarning("noIcon", "the game has no icon"), "com.x.cat"))
        assertEquals(WarningText.ExamplePackage, WarningText.of(ExportWarning("examplePackage", "package name"), "com.example.cat"))
        assertEquals(WarningText.Uppercase, WarningText.of(ExportWarning("uppercasePackage", "package name"), "com.My.cat"))
        assertEquals(WarningText.JavaKeyword("new"), WarningText.of(ExportWarning("javaKeywordPackage", "package name"), "com.new.cat"))
        // Unknown kinds (and a keyword the editor cannot find) show the engine's text with a capital.
        assertEquals(WarningText.Plain("Something new"), WarningText.of(ExportWarning("later", "something new"), "com.x.cat"))
        assertEquals(WarningText.Plain("Package name x"), WarningText.of(ExportWarning("javaKeywordPackage", "package name x"), "com.x.cat"))
        assertEquals(WarningText.Plain("Old engine"), WarningText.of(ExportWarning("", "old engine"), "com.x.cat"))
    }

    @Test
    fun installFailures() {
        assertEquals(
            InstallFailure.SignatureConflict,
            ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE, "INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match"),
        )
        assertEquals(InstallFailure.Downgrade, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_CONFLICT, "INSTALL_FAILED_VERSION_DOWNGRADE"))
        assertEquals(InstallFailure.Incompatible, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE, "INSTALL_FAILED_NO_MATCHING_ABIS"))
        assertEquals(InstallFailure.SignatureConflict, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_CONFLICT, ""))
        assertEquals(InstallFailure.Cancelled, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_ABORTED, ""))
        assertEquals(InstallFailure.Storage, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_STORAGE, ""))
        assertEquals(InstallFailure.Blocked, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_BLOCKED, ""))
        assertEquals(InstallFailure.Invalid, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE_INVALID, ""))
        assertEquals(InstallFailure.Other, ApkInstaller.failureOf(PackageInstaller.STATUS_FAILURE, "x"))
    }
}
