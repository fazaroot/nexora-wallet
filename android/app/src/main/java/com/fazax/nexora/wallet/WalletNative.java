package com.fazax.nexora.wallet;

import android.content.Context;

import java.io.File;

/**
 * Jembatan JNI ke wallet-ffi (Rust). Semua data lewat JSON string.
 * Password/mnemonic tidak pernah di-log di lapisan ini.
 */
public final class WalletNative {
    private static boolean loaded = false;
    private static boolean initialized = false;

    private WalletNative() {}

    /** @return null bila siap, atau pesan error jujur. */
    public static synchronized String ensureInit(Context context) {
        if (initialized) return null;
        try {
            if (!loaded) {
                System.loadLibrary("nexora_wallet");
                loaded = true;
            }
            File dataDir = context.getFilesDir();
            String reply = nativeInit(dataDir.getAbsolutePath());
            if (reply != null && reply.contains("\"ok\":true")) {
                initialized = true;
                return null;
            }
            return reply == null ? "Inisialisasi native gagal" : reply;
        } catch (Throwable t) {
            return "Gagal memuat engine native ARM64: " + t.getMessage();
        }
    }

    public static String command(Context context, String payloadJson) {
        String error = ensureInit(context);
        if (error != null) {
            return "{\"ok\":false,\"error\":\"" + escapeJson(error) + "\"}";
        }
        try {
            String reply = nativeCommand(payloadJson);
            return reply == null
                    ? "{\"ok\":false,\"error\":\"Native tidak memberi respons\"}"
                    : reply;
        } catch (Throwable t) {
            return "{\"ok\":false,\"error\":\"Error native: "
                    + escapeJson(String.valueOf(t.getMessage())) + "\"}";
        }
    }

    static String escapeJson(String text) {
        return text.replace("\\", "\\\\").replace("\"", "\\\"")
                .replace("\n", "\\n").replace("\r", "\\r");
    }

    public static native String nativeInit(String dataDir);

    public static native String nativeCommand(String payloadJson);
}
