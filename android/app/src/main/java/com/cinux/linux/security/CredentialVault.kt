package com.cinux.linux.security

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed AES-256-GCM vault backed by Android Keystore.
 * Each secret entry is encrypted individually with a random 12-byte IV.
 * Ciphertexts are stored in noBackupFilesDir and excluded from Android backups.
 * Decrypted values are never logged or written back to disk in plaintext.
 */
class CredentialVault(context: Context) {
    private val appContext = context.applicationContext
    private val vaultFile = File(appContext.noBackupFilesDir, VAULT_FILE_NAME)
    private val lock = Any()

    companion object {
        private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
        private const val KEY_ALIAS = "cinux_remote_vault_v1"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_TAG_BITS = 128
        private const val IV_LEN_BYTES = 12
        private const val VAULT_FILE_NAME = "remote_secrets.enc"
    }

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }

        val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .build()
        keyGen.init(spec)
        return keyGen.generateKey()
    }

    private fun encryptString(plaintext: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))
        val combined = ByteArray(iv.size + ciphertext.size)
        System.arraycopy(iv, 0, combined, 0, iv.size)
        System.arraycopy(ciphertext, 0, combined, iv.size, ciphertext.size)
        return Base64.encodeToString(combined, Base64.NO_WRAP)
    }

    private fun decryptString(encoded: String): String? = runCatching {
        val combined = Base64.decode(encoded, Base64.NO_WRAP)
        if (combined.size <= IV_LEN_BYTES) return null
        val iv = combined.copyOfRange(0, IV_LEN_BYTES)
        val ciphertext = combined.copyOfRange(IV_LEN_BYTES, combined.size)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        String(cipher.doFinal(ciphertext), Charsets.UTF_8)
    }.getOrNull()

    private fun readStoreLocked(): JSONObject {
        if (!vaultFile.exists()) return JSONObject()
        return runCatching {
            JSONObject(vaultFile.readText(Charsets.UTF_8))
        }.getOrElse { JSONObject() }
    }

    private fun writeStoreLocked(obj: JSONObject) {
        val parent = vaultFile.parentFile
        if (parent != null && !parent.exists()) {
            parent.mkdirs()
        }
        val tmp = File(vaultFile.parentFile, "$VAULT_FILE_NAME.tmp")
        tmp.writeText(obj.toString(), Charsets.UTF_8)
        if (!tmp.renameTo(vaultFile)) {
            vaultFile.writeText(obj.toString(), Charsets.UTF_8)
            tmp.delete()
        }
    }

    private fun putSecret(entryKey: String, value: String) {
        synchronized(lock) {
            val obj = readStoreLocked()
            if (value.isEmpty()) {
                obj.remove(entryKey)
            } else {
                obj.put(entryKey, encryptString(value))
            }
            writeStoreLocked(obj)
        }
    }

    private fun getSecret(entryKey: String): String? {
        synchronized(lock) {
            val obj = readStoreLocked()
            val enc = obj.optString(entryKey).takeIf { it.isNotEmpty() } ?: return null
            return decryptString(enc)
        }
    }

    private fun hasSecret(entryKey: String): Boolean {
        synchronized(lock) {
            return readStoreLocked().has(entryKey)
        }
    }

    private fun removeSecret(vararg entryKeys: String) {
        synchronized(lock) {
            val obj = readStoreLocked()
            var changed = false
            entryKeys.forEach { k ->
                if (obj.has(k)) {
                    obj.remove(k)
                    changed = true
                }
            }
            if (changed) writeStoreLocked(obj)
        }
    }

    fun saveHostPassword(hostId: String, password: String) {
        putSecret("host:$hostId:password", password)
    }

    fun getHostPassword(hostId: String): String? = getSecret("host:$hostId:password")

    fun hasHostPassword(hostId: String): Boolean = hasSecret("host:$hostId:password")

    fun deleteHostSecrets(hostId: String) {
        removeSecret("host:$hostId:password")
    }

    fun saveKeyMaterial(keyId: String, privateKeyPem: String, passphrase: String) {
        synchronized(lock) {
            val obj = readStoreLocked()
            obj.put("key:$keyId:pem", encryptString(privateKeyPem))
            if (passphrase.isEmpty()) {
                obj.remove("key:$keyId:passphrase")
            } else {
                obj.put("key:$keyId:passphrase", encryptString(passphrase))
            }
            writeStoreLocked(obj)
        }
    }

    fun getKeyPrivatePem(keyId: String): String? = getSecret("key:$keyId:pem")

    fun getKeyPassphrase(keyId: String): String? = getSecret("key:$keyId:passphrase")

    fun hasKeyMaterial(keyId: String): Boolean = hasSecret("key:$keyId:pem")

    fun deleteKeySecrets(keyId: String) {
        removeSecret("key:$keyId:pem", "key:$keyId:passphrase")
    }
}
