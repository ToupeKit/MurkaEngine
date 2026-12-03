package com.kbs.murkaengine.editor.project

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class MprojDocumentTest {
    private val sample = """
        |mproj 1
        |
        |# a comment the editor must keep
        |name = "Cat Runner"
        |package = "com.example.catrunner"
        |future = {anything: [1, 2]}
        |display = {width: 1280, height: 720, stretch: "expand", orientation: "landscape"}
        |game = {gravity: 100.0, fpsLimit: 90}
        |""".trimMargin()

    @Test
    fun readsTheSettingsTheEditorShows() {
        val d = MprojDocument.parse(sample)
        assertEquals("Cat Runner", d.name)
        assertEquals("com.example.catrunner", d.packageName)
        assertEquals(Orientation.Landscape, d.orientation)
        assertEquals(90, d.fpsLimit)
        assertNull(d.icon)
    }

    @Test
    fun editsChangeOnlyTheirOwnLine() {
        val d = MprojDocument.parse(sample)
        d["name"] = DataValue.Str("Котик")
        d.setFpsLimit(0)
        d["icon"] = DataValue.Res("icon.png")
        val expected = sample
            .replace("name = \"Cat Runner\"", "name = \"Котик\"")
            .replace("game = {gravity: 100.0, fpsLimit: 90}", "game = {gravity: 100.0, fpsLimit: 0}") +
            "icon = res(\"icon.png\")\n"
        assertEquals(expected, d.text)
        assertEquals("icon.png", MprojDocument.parse(d.text).icon)
        d.remove("icon")
        assertEquals(expected.removeSuffix("icon = res(\"icon.png\")\n"), d.text)
    }

    @Test
    fun missingSettingsUseTheEngineDefaults() {
        val d = MprojDocument.parse("mproj 1\nname = \"G\"\n")
        assertEquals(MprojDocument.DEFAULT_FPS, d.fpsLimit)
        assertEquals(Orientation.Portrait, d.orientation)
        d.setFpsLimit(30)
        assertEquals("mproj 1\nname = \"G\"\ngame = {fpsLimit: 30}\n", d.text)
    }

    @Test
    fun orientationTurnsTheDesignSizeAround() {
        val d = MprojDocument.parse(sample)
        d.setOrientation(Orientation.Portrait)
        assertEquals(
            DataValue.MapValue(
                listOf(
                    "width" to DataValue.Int(720),
                    "height" to DataValue.Int(1280),
                    "stretch" to DataValue.Str("expand"),
                    "orientation" to DataValue.Str("portrait"),
                ),
            ),
            d["display"],
        )
    }

    @Test
    fun newProjectMatchesTheEngineExamples() {
        val text = MprojDocument.newProject(
            NewProjectSettings("Hello Murka", "com.example.hellomurka", Orientation.Landscape, 60, ScriptExtension.Murka),
        )
        val expected = """
            |mproj 1
            |
            |name = "Hello Murka"
            |package = "com.example.hellomurka"
            |version = "1.0.0"
            |versionCode = 1
            |engineVersion = "0.1.0"
            |mainScene = "Main"
            |scenes = {Main: {script: res("main.murka")}}
            |scriptExtension = ".murka"
            |display = {width: 1280, height: 720, stretch: "expand", orientation: "landscape"}
            |game = {fpsLimit: 60}
            |""".trimMargin()
        assertEquals(expected, text)

        val portrait = MprojDocument.parse(
            MprojDocument.newProject(NewProjectSettings("P", "a.b", Orientation.Portrait, 0, ScriptExtension.Mpl)),
        )
        assertEquals(Orientation.Portrait, portrait.orientation)
        assertEquals(0, portrait.fpsLimit)
        assertEquals(".mpl", portrait.scriptExtension)
        assertEquals(
            DataValue.MapValue(listOf("Main" to DataValue.MapValue(listOf("script" to DataValue.Res("main.mpl"))))),
            portrait["scenes"],
        )
    }

    @Test
    fun rejectsOtherFiles() {
        assertThrows(DataSyntaxException::class.java) { MprojDocument.parse("mscn 1\n") }
        assertThrows(DataSyntaxException::class.java) { MprojDocument.parse("mproj 2\n") }
        assertThrows(DataSyntaxException::class.java) { MprojDocument.parse("mproj 1\nname = \"a\" extra\n") }
    }

    /** The engine's example manifests are canonical, so the Kotlin writer must reproduce each entry. */
    @Test
    fun writerReproducesTheEngineExamples() {
        val examples = File("../../engine/examples").takeIf { it.isDirectory } ?: return
        val manifests = examples.walkTopDown().filter { it.name == MprojDocument.FILE_NAME }.toList()
        assertTrue(manifests.isNotEmpty())
        for (file in manifests) {
            val text = file.readText()
            val d = MprojDocument.parse(text)
            for (e in d.entries) {
                assertEquals("${file.path}: ${e.key}", text.substring(e.start, e.end), assignment(e.key, e.value))
            }
        }
    }
}
