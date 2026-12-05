package com.kbs.murkaengine.editor.export

/** Overwrites the characters of a password (a [CharArray] can be wiped, a String cannot). */
fun CharArray.wipe() = fill('\u0000')

/**
 * The passwords of one key: the keystore password and, for JKS keys that have their own, the
 * key password. Owns its arrays: [wipe] when done.
 */
class KeyPasswords(val store: CharArray, val key: CharArray? = null) {
    fun copy() = KeyPasswords(store.copyOf(), key?.copyOf())

    fun wipe() {
        store.wipe()
        key?.wipe()
    }
}

/**
 * Key passwords for the editor session (docs/export.md §11.3): kept in memory per key id, so
 * a second export does not ask again; gone with the process. Never written anywhere (files,
 * logs, DataStore, Intents or saved state). Every value going in or out is a copy, so callers
 * wipe their own arrays freely.
 */
class PasswordCache {
    private val passwords = HashMap<String, KeyPasswords>()

    @Synchronized
    fun get(keyId: String): KeyPasswords? = passwords[keyId]?.copy()

    @Synchronized
    fun has(keyId: String): Boolean = keyId in passwords

    /** Keeps a copy of [value] (an older one is wiped). */
    @Synchronized
    fun put(keyId: String, value: KeyPasswords) {
        passwords.remove(keyId)?.wipe()
        passwords[keyId] = value.copy()
    }

    /** Wipes and forgets one key's passwords (a wrong password, a deleted key). */
    @Synchronized
    fun forget(keyId: String) {
        passwords.remove(keyId)?.wipe()
    }

    @Synchronized
    fun clear() {
        passwords.values.forEach(KeyPasswords::wipe)
        passwords.clear()
    }
}
