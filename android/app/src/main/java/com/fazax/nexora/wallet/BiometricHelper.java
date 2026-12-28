package com.fazax.nexora.wallet;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import androidx.annotation.NonNull;
import androidx.biometric.BiometricManager;
import androidx.biometric.BiometricPrompt;
import androidx.core.content.ContextCompat;
import androidx.fragment.app.FragmentActivity;

import java.nio.charset.StandardCharsets;
import java.security.KeyStore;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Unlock biometrik opt-in: password vault dienkripsi kunci AES-256-GCM
 * Android Keystore yang mewajibkan autentikasi biometrik per pemakaian.
 * Password hasil dekripsi hanya dipakai di Kotlin untuk memanggil
 * native unlock — tidak pernah dikirim ke JavaScript.
 *
 * Belum teruji di perangkat fisik; UI menandainya sebagai opsi
 * tambahan, password tetap jalur utama.
 */
public final class BiometricHelper {
    private static final String KEY_ALIAS = "nexora_wallet_biometric";
    private static final String PREFS = "nexora_biometric";
    private static final String PREF_IV = "iv";
    private static final String PREF_CIPHERTEXT = "ciphertext";

    public interface Callback {
        void onSuccess(String passwordOrNull);

        void onError(String message);
    }

    private BiometricHelper() {}

    public static boolean isAvailable(Context context) {
        int result = BiometricManager.from(context)
                .canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG);
        return result == BiometricManager.BIOMETRIC_SUCCESS;
    }

    public static boolean isEnabled(Context context) {
        SharedPreferences prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        return prefs.contains(PREF_CIPHERTEXT);
    }

    public static void disable(Context context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply();
        try {
            KeyStore keyStore = KeyStore.getInstance("AndroidKeyStore");
            keyStore.load(null);
            if (keyStore.containsAlias(KEY_ALIAS)) {
                keyStore.deleteEntry(KEY_ALIAS);
            }
        } catch (Exception ignored) {
            // Ciphertext sudah dihapus; kunci yatim tidak bisa dipakai.
        }
    }

    private static SecretKey getOrCreateKey() throws Exception {
        KeyStore keyStore = KeyStore.getInstance("AndroidKeyStore");
        keyStore.load(null);
        if (keyStore.containsAlias(KEY_ALIAS)) {
            return (SecretKey) keyStore.getKey(KEY_ALIAS, null);
        }
        KeyGenerator generator = KeyGenerator.getInstance(
                KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setUserAuthenticationRequired(true)
                .setInvalidatedByBiometricEnrollment(true)
                .build());
        return generator.generateKey();
    }

    /** Aktifkan: enkripsi password setelah prompt biometrik sukses. */
    public static void enable(FragmentActivity activity, String password, Callback callback) {
        try {
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey());
            BiometricPrompt prompt = buildPrompt(activity, new BiometricPrompt.AuthenticationCallback() {
                @Override
                public void onAuthenticationSucceeded(
                        @NonNull BiometricPrompt.AuthenticationResult result) {
                    try {
                        Cipher authedCipher = result.getCryptoObject().getCipher();
                        byte[] ciphertext = authedCipher.doFinal(
                                password.getBytes(StandardCharsets.UTF_8));
                        activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                                .edit()
                                .putString(PREF_IV, Base64.encodeToString(
                                        authedCipher.getIV(), Base64.NO_WRAP))
                                .putString(PREF_CIPHERTEXT, Base64.encodeToString(
                                        ciphertext, Base64.NO_WRAP))
                                .apply();
                        callback.onSuccess(null);
                    } catch (Exception e) {
                        callback.onError("Enkripsi biometrik gagal: " + e.getMessage());
                    }
                }

                @Override
                public void onAuthenticationError(int errorCode, @NonNull CharSequence errString) {
                    callback.onError("Biometrik dibatalkan/gagal: " + errString);
                }
            });
            prompt.authenticate(promptInfo("Aktifkan unlock biometrik"),
                    new BiometricPrompt.CryptoObject(cipher));
        } catch (Exception e) {
            callback.onError("Biometrik tidak dapat disiapkan: " + e.getMessage());
        }
    }

    /** Dekripsi password setelah prompt biometrik sukses. */
    public static void unlock(FragmentActivity activity, Callback callback) {
        try {
            SharedPreferences prefs = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
            String ivText = prefs.getString(PREF_IV, null);
            String ciphertextText = prefs.getString(PREF_CIPHERTEXT, null);
            if (ivText == null || ciphertextText == null) {
                callback.onError("Unlock biometrik belum diaktifkan");
                return;
            }
            byte[] iv = Base64.decode(ivText, Base64.NO_WRAP);
            byte[] ciphertext = Base64.decode(ciphertextText, Base64.NO_WRAP);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(),
                    new GCMParameterSpec(128, iv));
            BiometricPrompt prompt = buildPrompt(activity, new BiometricPrompt.AuthenticationCallback() {
                @Override
                public void onAuthenticationSucceeded(
                        @NonNull BiometricPrompt.AuthenticationResult result) {
                    try {
                        Cipher authedCipher = result.getCryptoObject().getCipher();
                        byte[] plain = authedCipher.doFinal(ciphertext);
                        callback.onSuccess(new String(plain, StandardCharsets.UTF_8));
                    } catch (Exception e) {
                        callback.onError(
                                "Dekripsi biometrik gagal (mungkin sidik jari baru terdaftar); pakai password lalu aktifkan ulang.");
                    }
                }

                @Override
                public void onAuthenticationError(int errorCode, @NonNull CharSequence errString) {
                    callback.onError("Biometrik dibatalkan/gagal: " + errString);
                }
            });
            prompt.authenticate(promptInfo("Buka kunci NEXORA Wallet"),
                    new BiometricPrompt.CryptoObject(cipher));
        } catch (Exception e) {
            callback.onError("Biometrik tidak dapat disiapkan: " + e.getMessage());
        }
    }

    private static BiometricPrompt buildPrompt(
            FragmentActivity activity,
            BiometricPrompt.AuthenticationCallback callback) {
        return new BiometricPrompt(
                activity, ContextCompat.getMainExecutor(activity), callback);
    }

    private static BiometricPrompt.PromptInfo promptInfo(String title) {
        return new BiometricPrompt.PromptInfo.Builder()
                .setTitle(title)
                .setSubtitle("Konfirmasi sidik jari/wajah")
                .setNegativeButtonText("Batal")
                .setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                .build();
    }
}
