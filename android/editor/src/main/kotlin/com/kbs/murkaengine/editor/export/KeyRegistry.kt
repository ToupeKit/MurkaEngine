package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.util.JsonWriter
import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.objects
import com.kbs.murkaengine.editor.util.str
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.UUID

/**
 * A signing key the editor keeps (docs/export.md §11.2). The key file stays encrypted with its
 * password, which is never stored.
 */
data class KeyEntry(
    val id: String,
    /** What the list shows: the owner's name of a created key, the file name of an imported one. */
    val name: String,
    /** The key file's name in the key folder. */
    val file: String,
    /** "pkcs12" or "jks". */
    val format: String,
    val alias: String,
    /** `CN=...` of the certificate. */
    val subject: String,
    /** `YYYY-MM-DD`. */
    val notAfter: String,
    /** SHA-256 of the certificate, lowercase hex. */
    val sha256: String,
    val created: Long,
) {
    /** The first bytes of the fingerprint, `AB:CD:EF:12`, for lists. */
    val shortFingerprint: String get() = KeyRegistry.fingerprint(sha256, 6)

    val fullFingerprint: String get() = KeyRegistry.fingerprint(sha256, sha256.length / 2)
}

/** One key of a key file, as `keystoreInspect` answers. */
data class KeyInfo(
    val alias: String,
    val algorithm: String,
    val bits: Int,
    val subject: String,
    val notAfter: String,
    val sha256: String,
)

/**
 * The editor's keys: `noBackupFilesDir/keys/` holds the key files and `keys.json`, the list
 * (docs/export.md §11.2). Not backed up and not in any project, so keys never leave the phone
 * unless the user saves a copy. The default key ("for testing") is `default.p12` in the same
 * folder, made on the first export without an own key; it is not in the list.
 *
 * Plain files and JSON, no Android API: JVM unit tests use a temporary folder.
 */
class KeyRegistry(val dir: File) {
    private val listFile = File(dir, "keys.json")

    val defaultKeyFile: File get() = File(dir, DEFAULT_FILE)

    @Synchronized
    fun list(): List<KeyEntry> = if (listFile.isFile) {
        try {
            decode(listFile.readText())
        } catch (e: MiniJson.ParseException) {
            // Never lose the list silently: keep the broken file for inspection.
            listFile.copyTo(File(dir, "keys.json.broken"), overwrite = true)
            emptyList()
        }
    } else {
        emptyList()
    }

    fun get(id: String): KeyEntry? = list().firstOrNull { it.id == id }

    fun fileOf(entry: KeyEntry): File = File(dir, entry.file)

    /** A new key file name (never an existing one): `<id>.<ext>`. */
    fun newKeyFile(ext: String): Pair<String, File> {
        dir.mkdirs()
        while (true) {
            val id = UUID.randomUUID().toString()
            val f = File(dir, "$id.$ext")
            if (!f.exists()) return id to f
        }
    }

    /**
     * Copies an imported key file into the key folder (at most [MAX_KEY_FILE] bytes: key files
     * are a few KB). Returns its id and file; [discard] it if the import is not finished.
     */
    fun copyIn(input: InputStream, originalName: String): Pair<String, File> {
        val (id, file) = newKeyFile(extensionOf(originalName))
        try {
            file.outputStream().use { out ->
                val buf = ByteArray(8192)
                var total = 0L
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > MAX_KEY_FILE) throw KeyFileTooBig()
                    out.write(buf, 0, n)
                }
            }
        } catch (e: Exception) {
            file.delete()
            throw e
        }
        return id to file
    }

    class KeyFileTooBig : IOException("this file is too big to be a key file")

    fun discard(file: File) {
        if (file.parentFile == dir && isKeyFileName(file.name)) file.delete()
    }

    @Synchronized
    fun add(entry: KeyEntry) = save(list().filter { it.id != entry.id } + entry)

    /**
     * Removes a key from the list and deletes its file, if it is one the registry made
     * ([isKeyFileName]): an edited keys.json can never delete the default key or the list.
     */
    @Synchronized
    fun remove(id: String) {
        val all = list()
        val entry = all.firstOrNull { it.id == id } ?: return
        save(all - entry)
        if (isKeyFileName(entry.file)) fileOf(entry).delete()
    }

    private fun save(entries: List<KeyEntry>) {
        dir.mkdirs()
        val tmp = File(dir, "keys.json.tmp")
        tmp.writeText(encode(entries))
        if (!tmp.renameTo(listFile)) {
            tmp.delete()
            throw IOException("cannot save the key list")
        }
    }

    companion object {
        const val DEFAULT_ID = "default"
        const val DEFAULT_FILE = "default.p12"

        /** The default key's password is public, like the Android SDK's debug.keystore. */
        const val DEFAULT_PASSWORD = "android"
        const val DEFAULT_ALIAS = "androiddebugkey"
        const val DEFAULT_NAME = "MurkaEngine Default Key"

        /** Validity of new keys: about 27 years (Google Play needs keys valid past 2033). */
        const val KEY_DAYS = 10_000

        /** keytool's rule. */
        const val MIN_PASSWORD = 6
        const val DEFAULT_KEY_ALIAS = "game"
        const val MAX_KEY_FILE = 1L shl 20
        private val KEY_EXTENSIONS = setOf("p12", "pfx", "jks", "keystore")

        private val KEY_FILE_NAME = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\\.(p12|pfx|jks|keystore|key)")

        /** Is [name] a key file name [newKeyFile] makes (`<uuid>.<ext>`)? Never `default.p12` or `keys.json`. */
        fun isKeyFileName(name: String): Boolean = KEY_FILE_NAME.matches(name)

        /** The extension a copied key file keeps (the format is detected from its bytes). */
        fun extensionOf(name: String): String =
            name.substringAfterLast('.', "").lowercase().takeIf { it in KEY_EXTENSIONS } ?: "key"

        /** A key name (alias) for a new key: Latin letters, digits, `_`, `-`, `.` (murka-export's rule). */
        fun isValidAlias(alias: String): Boolean =
            alias.isNotEmpty() && alias.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "_-." }

        /** `AB:CD:...` of the first [bytes] bytes of a hex digest. */
        fun fingerprint(hex: String, bytes: Int): String =
            hex.chunked(2).take(bytes).joinToString(":") { it.uppercase() }

        fun encode(entries: List<KeyEntry>): String = JsonWriter.write(
            linkedMapOf(
                "version" to 1,
                "keys" to entries.map {
                    linkedMapOf(
                        "id" to it.id,
                        "name" to it.name,
                        "file" to it.file,
                        "format" to it.format,
                        "alias" to it.alias,
                        "subject" to it.subject,
                        "notAfter" to it.notAfter,
                        "sha256" to it.sha256,
                        "created" to it.created,
                    )
                },
            ),
        ) + "\n"

        @Suppress("UNCHECKED_CAST")
        fun decode(text: String): List<KeyEntry> {
            val root = MiniJson.parse(text) as? Map<String, Any?> ?: throw MiniJson.ParseException("not an object")
            return (root["keys"] as? List<*>).orEmpty().mapNotNull { item ->
                val m = item as? Map<String, Any?> ?: return@mapNotNull null
                val id = m.str("id").takeIf { it.isNotEmpty() } ?: return@mapNotNull null
                val file = m.str("file")
                // A file name only: the list can never point outside the key folder.
                if (file.isEmpty() || '/' in file || '\\' in file || file.startsWith(".")) return@mapNotNull null
                KeyEntry(
                    id = id,
                    name = m.str("name"),
                    file = file,
                    format = m.str("format"),
                    alias = m.str("alias"),
                    subject = m.str("subject"),
                    notAfter = m.str("notAfter"),
                    sha256 = m.str("sha256"),
                    created = (m["created"] as? Number)?.toLong() ?: 0L,
                )
            }
        }

        /** Parses a `keystoreInspect`/`keystoreCreate` success answer's keys. */
        fun parseKeys(root: Map<String, Any?>): List<KeyInfo> =
            root.objects("keys").map {
                KeyInfo(
                    alias = it.str("alias"),
                    algorithm = it.str("algorithm"),
                    bits = (it["bits"] as? Number)?.toInt() ?: 0,
                    subject = it.str("subject"),
                    notAfter = it.str("notAfter"),
                    sha256 = it.str("certSha256"),
                )
            }
    }
}
