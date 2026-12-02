package app.motile.core

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** The user and password of each Mac server's lock screen, sealed with a key of this device's keystore that never leaves it. */
object ScreenCredentials {
    data class Kept(val user: String, val password: String)

    private const val ALIAS = "app.motile.screen"
    private lateinit var shared: SharedPreferences

    fun start(context: Context) {
        shared = context.getSharedPreferences("motile.screen", Context.MODE_PRIVATE)
    }

    fun load(serverID: String): Kept? {
        val sealed = shared.getString(serverID, null)?.let { Base64.decode(it, Base64.NO_WRAP) } ?: return null
        if (sealed.size <= IV) return null
        val opened = runCatching {
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV))
            cipher.doFinal(sealed, IV, sealed.size - IV)
        }.getOrNull() ?: return null
        val json = parseJSON(String(opened)) ?: return null
        return Kept(json.string("user"), json.string("password"))
    }

    fun save(serverID: String, kept: Kept) {
        if (load(serverID) == kept) return
        val sealed = runCatching {
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.ENCRYPT_MODE, key())
            cipher.iv + cipher.doFinal(json("user" to kept.user, "password" to kept.password).toString().toByteArray())
        }.getOrNull() ?: return
        shared.edit { putString(serverID, Base64.encodeToString(sealed, Base64.NO_WRAP)) }
    }

    /** Keeps the user, to fill in the next time, without the password that was refused. */
    fun forgetPassword(serverID: String) {
        val kept = load(serverID) ?: return
        save(serverID, kept.copy(password = ""))
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build(),
        )
        return generator.generateKey()
    }

    private const val CIPHER = "AES/GCM/NoPadding"
    private const val IV = 12
}
