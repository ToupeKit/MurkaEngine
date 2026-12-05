package com.kbs.murkaengine.editor.export

import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.ui.components.ChoiceLayout
import java.io.File
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** M15 tester: hostile inputs for the editor's export logic (JVM only). */
class M15TesterTest {
    private val temp: File = Files.createTempDirectory("murka-m15t").toFile()

    @After
    fun cleanUp() {
        temp.deleteRecursively()
    }

    private val manifest = "mproj 1\n\nname = \"Cat Game\"\n"

    private fun zipOf(vararg names: String, extra: Map<String, String> = emptyMap()): File {
        val f = File(temp, "t-${System.nanoTime()}.zip")
        ZipOutputStream(f.outputStream()).use { z ->
            for (n in names) {
                z.putNextEntry(ZipEntry(n))
                z.write((extra[n] ?: if (n.endsWith("project.mproj")) manifest else "x").toByteArray())
                z.closeEntry()
            }
        }
        return f
    }

    // ---- ProjectZip ------------------------------------------------------------------------

    @Test
    fun safePathRefusesEveryEscape() {
        val bad = listOf(
            "../x", "a/../../x", "/abs", "C:\\x", "c:/x", "a\\..\\b", "..", "a/..", "a/b/../../../c",
            "a\u0000b", "a\nb", "a\u007fb", "\\\\server\\share\\x", "..\\..\\x",
        )
        for (n in bad) {
            assertThrows("accepted $n", ProjectZip.ImportProblem.Unsafe::class.java) { ProjectZip.safePath(n) }
        }
        val good = listOf("a.txt", "a/b/c.png", "котик.png", "a b/c d.txt", "emoji\uD83D\uDC31.txt", "a/./b", "a//b", "dir/")
        for (n in good) {
            val p = ProjectZip.safePath(n)
            assertFalse("$n -> $p", p.startsWith("/") || p.split('/').any { it == ".." })
        }
    }

    @Test
    fun hostileEntriesInARealZipNeverGetPlanned() {
        for (name in listOf("../evil.txt", "good/../../evil.txt", "/etc/evil", "C:\\evil", "a\\..\\..\\evil")) {
            val zip = zipOf("project.mproj", name)
            ZipFile(zip).use { z ->
                assertThrows("accepted $name", ProjectZip.ImportProblem.Unsafe::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
            }
        }
        // a hostile entry inside the single top folder too
        ZipFile(zipOf("Game/project.mproj", "Game/../../evil")).use { z ->
            assertThrows(ProjectZip.ImportProblem.Unsafe::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
        }
    }

    @Test
    fun entriesThatNormalizeToTheSamePathDoNotCrashThePlan() {
        ZipFile(zipOf("project.mproj", "a.txt", "./a.txt", "sub//a.txt", "sub/a.txt")).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertTrue(plan.files.map { it.path }.toSet().containsAll(setOf("project.mproj", "a.txt", "sub/a.txt")))
        }
    }

    @Test
    fun sixtyThousandAndOneEntriesAreRefusedAndSixtyThousandAreNot() {
        val many = zipOf(*Array(ProjectZip.MAX_ENTRIES + 1) { "f$it.txt" })
        ZipFile(many).use { z ->
            assertThrows(ProjectZip.ImportProblem.TooManyFiles::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
        }
        val ok = zipOf("project.mproj", *Array(ProjectZip.MAX_ENTRIES - 1) { "f$it.txt" })
        ZipFile(ok).use { z -> assertEquals(ProjectZip.MAX_ENTRIES, ProjectZip.plan(z, Long.MAX_VALUE).files.size) }
    }

    @Test
    fun onlyJunkOrEmptyZipsAreNoProject() {
        for (names in listOf(emptyList(), listOf("__MACOSX/project.mproj"), listOf(".DS_Store"), listOf("a/", "b/"))) {
            ZipFile(zipOf(*names.toTypedArray())).use { z ->
                assertThrows(names.toString(), ProjectZip.ImportProblem.NoProject::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
            }
        }
    }

    @Test
    fun keysAreNeverImportedInAnyCase() {
        ZipFile(zipOf("project.mproj", "a.JKS", "b/c.P12", "d.Keystore", "e.PEM", "f.pfx", "g.key", "h.keys", "i.p12.txt")).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals(setOf("a.JKS", "b/c.P12", "d.Keystore", "e.PEM", "f.pfx", "g.key"), plan.skippedKeys.toSet())
            assertEquals(setOf("project.mproj", "h.keys", "i.p12.txt"), plan.files.map { it.path }.toSet())
        }
    }

    @Test
    fun brokenManifestStillPlansWithoutAName() {
        ZipFile(zipOf("project.mproj", extra = mapOf("project.mproj" to "this is not a manifest \u0000\u0001"))).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertNull(plan.gameName)
        }
    }

    @Test
    fun folderNames() {
        for (n in listOf("...", "", "  ", "../..", "a/b", "a\\b", "con:", "\u0000x", "x".repeat(500))) {
            val f = ProjectZip.folderName(n)
            assertTrue("$n -> $f", f.isNotEmpty() && f.length <= 80 && !f.contains('/') && !f.contains('\\') && f != "." && f != "..")
        }
    }

    @Test
    fun folderNameNeverSplitsASurrogatePair() {
        val f = ProjectZip.folderName("a".repeat(79) + "\uD83D\uDC31")
        assertFalse("ends with a lone high surrogate: ${f.last().code}", Character.isHighSurrogate(f.last()))
    }

    @Test
    fun uniqueNameTerminatesAndIsUnique() {
        val taken = (2..50).map { "G ($it)" } + "G" + "g (51)"
        val u = ProjectZip.uniqueName("g", taken)
        assertFalse(taken.map { it.lowercase() }.contains(u.lowercase()))
        assertEquals("Game", ProjectZip.uniqueName("   ", emptyList()))
    }

    // ---- KeyRegistry ------------------------------------------------------------------------

    @Test
    fun hostileKeyListsNeverCrashOrEscape() {
        val dir = File(temp, "keys").also { it.mkdirs() }
        val r = KeyRegistry(dir)
        val lists = listOf(
            "", "[]", "null", "42", "\"x\"", "{", "{\"keys\":\"x\"}", "{\"keys\":[1,null,[],{}]}",
            "{\"keys\":[{\"id\":5,\"file\":\"a.p12\"}]}", "{\"keys\":[{\"id\":\"a\",\"file\":\"../../etc/passwd\"}]}",
            "{\"keys\":[{\"id\":\"a\",\"file\":\"..\"}]}", "{\"keys\":[{\"id\":\"a\",\"file\":\"x/y\"}]}",
            "{\"keys\":[{\"id\":\"a\",\"file\":\"x\\\\y\"}]}", "\u0000\u0000\u0000", "{\"keys\":[" + "{\"id\":\"a\",\"file\":\"a.p12\"},".repeat(5000) + "{}]}",
        )
        for (text in lists) {
            File(dir, "keys.json").writeText(text)
            val got = r.list()
            for (e in got) {
                assertFalse("${e.file} escapes", '/' in e.file || '\\' in e.file || e.file.startsWith("."))
                assertEquals(dir, r.fileOf(e).parentFile)
            }
        }
    }

    @Test
    fun removingAnEntryNeverDeletesTheDefaultKeyOrTheList() {
        val dir = File(temp, "keys2").also { it.mkdirs() }
        val r = KeyRegistry(dir)
        r.defaultKeyFile.writeText("default key bytes")
        for (file in listOf("default.p12", "keys.json")) {
            File(dir, "keys.json").writeText(
                KeyRegistry.encode(listOf(KeyEntry("x", "n", file, "pkcs12", "a", "CN=n", "2054-01-01", "ab", 1L))),
            )
            r.remove("x")
            assertTrue("remove(x) with file=$file deleted the default key", r.defaultKeyFile.exists())
            assertTrue("remove(x) with file=$file deleted the list", File(dir, "keys.json").exists())
        }
        // A key file the registry made is still deleted.
        val (id, made) = r.newKeyFile("p12")
        made.writeText("k")
        r.add(KeyEntry(id, "n", made.name, "pkcs12", "a", "CN=n", "2054-01-01", "ab", 1L))
        r.remove(id)
        assertFalse(made.exists())
    }

    @Test
    fun copyInRefusesBigFilesAndCleansUp() {
        val r = KeyRegistry(File(temp, "keys3"))
        val big = java.io.ByteArrayInputStream(ByteArray((KeyRegistry.MAX_KEY_FILE + 1).toInt()))
        assertThrows(KeyRegistry.KeyFileTooBig::class.java) { r.copyIn(big, "k.p12") }
        assertEquals(0, File(temp, "keys3").listFiles { f -> f.extension == "p12" }!!.size)
        // odd original names only ever give a known extension
        for (n in listOf("../../x.p12", "x.P12", "x.p12.exe", "", ".", "x.", "x.jks\u0000", "noext")) {
            val ext = KeyRegistry.extensionOf(n)
            assertTrue("$n -> $ext", ext in setOf("p12", "pfx", "jks", "keystore", "key"))
        }
        assertEquals("p12", KeyRegistry.extensionOf("../../x.p12"))
        assertEquals("key", KeyRegistry.extensionOf("x.p12.exe"))
    }

    @Test
    fun aliasRules() {
        for (a in listOf("", " ", "a b", "a/b", "ключ", "a\u0000", "a\n")) assertFalse("'$a'", KeyRegistry.isValidAlias(a))
        for (a in listOf("game", "My-Key_1.0", "A")) assertTrue(a, KeyRegistry.isValidAlias(a))
    }

    // ---- PasswordCache ---------------------------------------------------------------------

    @Test
    fun passwordCacheSurvivesConcurrentUse() {
        val cache = PasswordCache()
        val pool = Executors.newFixedThreadPool(8)
        val done = CountDownLatch(8)
        val errors = java.util.concurrent.ConcurrentLinkedQueue<Throwable>()
        repeat(8) { t ->
            pool.execute {
                try {
                    repeat(2000) { i ->
                        val k = "k${i % 5}"
                        when ((i + t) % 4) {
                            0 -> cache.put(k, KeyPasswords("secret$i".toCharArray(), "key$i".toCharArray()))
                            1 -> cache.get(k)?.wipe()
                            2 -> cache.forget(k)
                            else -> if (i % 500 == 0) cache.clear() else cache.has(k)
                        }
                    }
                } catch (e: Throwable) {
                    errors += e
                } finally {
                    done.countDown()
                }
            }
        }
        done.await()
        pool.shutdown()
        assertTrue(errors.toString(), errors.isEmpty())
    }

    @Test
    fun wipingACopyNeverTouchesTheCache() {
        val cache = PasswordCache()
        cache.put("k", KeyPasswords("secret".toCharArray(), "kp".toCharArray()))
        cache.get("k")!!.wipe()
        val again = cache.get("k")!!
        assertEquals("secret", String(again.store))
        assertEquals("kp", String(again.key!!))
        cache.clear()
        assertNull(cache.get("k"))
        assertFalse(cache.has("k"))
    }

    // ---- ExportAnswers / request / warnings -----------------------------------------------

    @Test
    fun malformedEngineAnswersGiveErrorsNotCrashes() {
        val answers = listOf(
            "", "null", "[]", "{", "{}", "{\"ok\":\"true\"}", "{\"ok\":false}", "{\"ok\":false,\"kind\":5,\"hints\":\"x\"}",
            "{\"ok\":true}", "{\"ok\":true,\"abis\":\"x\",\"warnings\":5,\"warningKinds\":[1,2],\"size\":\"big\"}",
            "{\"ok\":true,\"size\":1e400,\"versionCode\":-1}", "{\"ok\":true,\"warnings\":[\"a\"],\"warningKinds\":[\"x\",\"y\",\"z\"]}",
        )
        for (a in answers) {
            val r = runCatching { ExportAnswers.parseExport(a) }
            assertTrue("parseExport threw for ${a.take(40)}: ${r.exceptionOrNull()}", r.isSuccess)
            val k = runCatching { ExportAnswers.parseKeys(a) }
            assertTrue("parseKeys threw for ${a.take(40)}: ${k.exceptionOrNull()}", k.isSuccess)
        }
        val ok = ExportAnswers.parseExport("{\"ok\":true,\"warnings\":[\"a\"],\"warningKinds\":[\"x\",\"y\"]}").getOrThrow()
        assertEquals(listOf(ExportWarning("x", "a")), ok.warnings)
        assertEquals("io", ExportAnswers.parseExport("{\"ok\":false}").exceptionOrNull()!!.exportError().kind)
    }

    @Test
    fun deeplyNestedJsonIsAParseError() {
        val deep = "[".repeat(5000)
        assertNotNull(runCatching { ExportAnswers.parseExport(deep) }.getOrNull())
        assertNotNull(runCatching { com.kbs.murkaengine.editor.util.MiniJson.parse(deep) }.exceptionOrNull() as? com.kbs.murkaengine.editor.util.MiniJson.ParseException)
    }

    @Test
    fun requestWithHostilePathsKeepsEveryValueOnItsOwnLine() {
        val weird = listOf("/a b/c\"d", "/a\\b", "/кот/\uD83D\uDC31", "/line\nbreak", "/tab\there", "/#hash", "/a=b", "/{x}", "/[1]")
        for (p in weird) {
            val text = ExportRequest.write(File(p), File("/t.apk"), listOf(p), listOf("arm64-v8a"), File("/k.p12"), null, File("/o"), false)
            assertTrue(text.startsWith("mexport 1\n"))
            // an injected newline must not create a new assignment such as `defaultKey`
            val assignments = text.lines().drop(2).filter { Regex("^[a-zA-Z]+ = ").containsMatchIn(it) }.map { it.substringBefore(' ') }
            assertEquals("path $p", listOf("project", "template", "libs", "abis", "key", "outputDir", "defaultKey"), assignments)
        }
    }

    @Test
    fun warningTextsForUnknownAndEmptyKinds() {
        assertEquals(WarningText.Plain("Hello"), WarningText.of(ExportWarning("", "hello"), "a.b"))
        assertEquals(WarningText.Plain(""), WarningText.of(ExportWarning("brandNew", ""), "a.b"))
        assertEquals(WarningText.NoIcon, WarningText.of(ExportWarning("noIcon", "x"), "a.b"))
        // javaKeywordPackage for a package that has no keyword part falls back to the message
        assertTrue(WarningText.of(ExportWarning("javaKeywordPackage", "msg"), "org.tester.app") is WarningText.Plain)
    }

    @Test
    fun installFailureMessagesWithOddStatuses() {
        for (status in listOf(Int.MIN_VALUE, -1, 0, 1, 99, Int.MAX_VALUE)) {
            assertNotNull(ApkInstaller.failureOf(status, ""))
            assertNotNull(ApkInstaller.failureOf(status, "x".repeat(100_000)))
        }
        // the message wins over the status (a cancel code with a signature message is a conflict)
        assertEquals(InstallFailure.SignatureConflict, ApkInstaller.failureOf(3, "INSTALL_FAILED_UPDATE_INCOMPATIBLE"))
        // lower case system text is not recognised: documents the (case sensitive) rule
        assertEquals(InstallFailure.Other, ApkInstaller.failureOf(1, "install_failed_version_downgrade"))
    }

    // ---- ChoiceLayout ---------------------------------------------------------------------

    @Test
    fun choiceLayoutOnlyGetsMoreRoomyWithMoreSpace() {
        val order = mapOf(ChoiceLayout.Stacked to 0, ChoiceLayout.RowWithoutIcons to 1, ChoiceLayout.RowWithIcons to 2)
        for (count in 1..6) for (icons in listOf(true, false)) for (label in listOf(0, 10, 60, 120, 400)) {
            var last = -1
            for (avail in 0..1500 step 5) {
                val l = order.getValue(ChoiceLayout.of(avail.dp, count, label.dp, icons))
                assertTrue("count=$count icons=$icons label=$label avail=$avail went $last -> $l", l >= last)
                last = l
            }
        }
        // degenerate inputs never throw
        for (a in listOf(0.dp, (-5).dp, Float.POSITIVE_INFINITY.dp, Float.NaN.dp)) {
            ChoiceLayout.of(a, 3, 50.dp, true)
            ChoiceLayout.of(a, 0, 50.dp, true)
            ChoiceLayout.of(a, -1, 50.dp, false)
            ChoiceLayout.of(600.dp, 3, a, true)
        }
    }
}
