package com.fazax.nexora.wallet;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.provider.OpenableColumns;
import android.util.Base64;

import androidx.activity.result.ActivityResult;
import androidx.core.content.ContextCompat;
import androidx.core.content.FileProvider;
import androidx.fragment.app.FragmentActivity;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.ActivityCallback;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.getcapacitor.annotation.Permission;
import com.getcapacitor.annotation.PermissionCallback;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Plugin Capacitor "NexoraWallet".
 * - command: JSON command ke Rust di background thread.
 * - relay*: koneksi WebSocket relay MCP.
 * - biometric*: unlock opt-in Android Keystore + BiometricPrompt.
 * - scanQr: pemindai QR kamera (CameraX + ML Kit).
 * - notify / requestNotificationPermission: notifikasi lokal.
 * - setBackgroundService / backgroundStatus: foreground service
 *   yang menjaga relay MCP tetap hidup di latar belakang.
 * - saveBackupFile / pickBackupFile: file .nexorabackup via SAF.
 */
@CapacitorPlugin(
        name = "NexoraWallet",
        permissions = {
                @Permission(alias = "camera", strings = {Manifest.permission.CAMERA}),
                @Permission(alias = "notifications",
                        strings = {Manifest.permission.POST_NOTIFICATIONS})
        })
public class WalletPlugin extends Plugin {

    /** Batas ukuran file backup dua arah (file asli jauh lebih kecil). */
    private static final int MAX_BACKUP_BYTES = 5 * 1024 * 1024;

    /** Bytes backup menunggu hasil SAF create document. */
    private byte[] pendingBackupBytes;
    private String pendingBackupFilename;

    @PluginMethod
    public void command(PluginCall call) {
        String payload = call.getString("payload", "{}");
        new Thread(() -> {
            String reply = WalletNative.command(getContext(), payload);
            JSObject result = new JSObject();
            result.put("reply", reply);
            call.resolve(result);
        }, "nexora-wallet-command").start();
    }

    @PluginMethod
    public void relayStart(PluginCall call) {
        String url = call.getString("url", "");
        if (url == null || url.trim().isEmpty()) {
            call.reject("URL relay kosong");
            return;
        }
        RelayClient.get(getContext()).start(url.trim());
        JSObject result = new JSObject();
        result.put("ok", true);
        call.resolve(result);
    }

    @PluginMethod
    public void relayStop(PluginCall call) {
        RelayClient.get(getContext()).stop();
        JSObject result = new JSObject();
        result.put("ok", true);
        call.resolve(result);
    }

    @PluginMethod
    public void relayStatus(PluginCall call) {
        RelayClient relay = RelayClient.get(getContext());
        JSObject result = new JSObject();
        result.put("connected", relay.isConnected());
        result.put("lastError", relay.lastError());
        call.resolve(result);
    }

    @PluginMethod
    public void biometricStatus(PluginCall call) {
        JSObject result = new JSObject();
        result.put("available", BiometricHelper.isAvailable(getContext()));
        result.put("enabled", BiometricHelper.isEnabled(getContext()));
        call.resolve(result);
    }

    @PluginMethod
    public void biometricEnable(PluginCall call) {
        String password = call.getString("password", "");
        if (password == null || password.isEmpty()) {
            call.reject("Password wajib untuk mengaktifkan biometrik");
            return;
        }
        FragmentActivity activity = getActivity();
        if (activity == null) {
            call.reject("Activity tidak tersedia");
            return;
        }
        activity.runOnUiThread(() -> BiometricHelper.enable(activity, password,
                new BiometricHelper.Callback() {
                    @Override
                    public void onSuccess(String ignored) {
                        JSObject result = new JSObject();
                        result.put("ok", true);
                        call.resolve(result);
                    }

                    @Override
                    public void onError(String message) {
                        JSObject result = new JSObject();
                        result.put("ok", false);
                        result.put("error", message);
                        call.resolve(result);
                    }
                }));
    }

    @PluginMethod
    public void biometricUnlock(PluginCall call) {
        FragmentActivity activity = getActivity();
        if (activity == null) {
            call.reject("Activity tidak tersedia");
            return;
        }
        activity.runOnUiThread(() -> BiometricHelper.unlock(activity,
                new BiometricHelper.Callback() {
                    @Override
                    public void onSuccess(String password) {
                        // Password hanya dipakai di sini, tidak ke JS.
                        new Thread(() -> {
                            String reply;
                            try {
                                JSONObject payload = new JSONObject();
                                payload.put("cmd", "unlock");
                                payload.put("password", password);
                                reply = WalletNative.command(
                                        getContext(), payload.toString());
                            } catch (Exception e) {
                                reply = "{\"ok\":false,\"error\":\"Unlock gagal\"}";
                            }
                            JSObject result = new JSObject();
                            result.put("reply", reply);
                            call.resolve(result);
                        }, "nexora-biometric-unlock").start();
                    }

                    @Override
                    public void onError(String message) {
                        JSObject result = new JSObject();
                        result.put("reply", "{\"ok\":false,\"error\":\""
                                + WalletNative.escapeJson(message) + "\"}");
                        call.resolve(result);
                    }
                }));
    }

    @PluginMethod
    public void biometricDisable(PluginCall call) {
        BiometricHelper.disable(getContext());
        JSObject result = new JSObject();
        result.put("ok", true);
        call.resolve(result);
    }

    // ------------------------------------------------------------------
    // scanQr
    // ------------------------------------------------------------------

    @PluginMethod
    public void scanQr(PluginCall call) {
        if (hasAndroidPermission(Manifest.permission.CAMERA)) {
            launchQrScanner(call);
        } else {
            requestPermissionForAlias("camera", call, "cameraPermissionCallback");
        }
    }

    @PermissionCallback
    private void cameraPermissionCallback(PluginCall call) {
        if (call == null) return;
        if (hasAndroidPermission(Manifest.permission.CAMERA)) {
            launchQrScanner(call);
        } else {
            JSObject result = new JSObject();
            result.put("error", "Izin kamera ditolak. NEXORA Wallet butuh "
                    + "izin Kamera hanya untuk memindai kode QR dan tidak "
                    + "menyimpan gambar. Aktifkan lewat Pengaturan > "
                    + "Aplikasi > NEXORA Wallet > Izin > Kamera.");
            call.resolve(result);
        }
    }

    private void launchQrScanner(PluginCall call) {
        Intent intent = new Intent(getContext(), QrScanActivity.class);
        startActivityForResult(call, intent, "scanQrCallback");
    }

    @ActivityCallback
    private void scanQrCallback(PluginCall call, ActivityResult activityResult) {
        if (call == null) return;
        Intent data = activityResult.getData();
        JSObject result = new JSObject();
        if (data != null && data.hasExtra(QrScanActivity.EXTRA_QR_ERROR)) {
            result.put("error", data.getStringExtra(QrScanActivity.EXTRA_QR_ERROR));
        } else if (activityResult.getResultCode() == Activity.RESULT_OK
                && data != null
                && data.getStringExtra(QrScanActivity.EXTRA_QR_TEXT) != null) {
            result.put("text", data.getStringExtra(QrScanActivity.EXTRA_QR_TEXT));
        } else {
            result.put("cancelled", true);
        }
        call.resolve(result);
    }

    // ------------------------------------------------------------------
    // Notifikasi lokal
    // ------------------------------------------------------------------

    @PluginMethod
    public void requestNotificationPermission(PluginCall call) {
        if (Build.VERSION.SDK_INT < 33
                || hasAndroidPermission(Manifest.permission.POST_NOTIFICATIONS)) {
            JSObject result = new JSObject();
            result.put("granted", true);
            call.resolve(result);
        } else {
            requestPermissionForAlias(
                    "notifications", call, "notificationPermissionCallback");
        }
    }

    @PermissionCallback
    private void notificationPermissionCallback(PluginCall call) {
        if (call == null) return;
        JSObject result = new JSObject();
        result.put("granted",
                hasAndroidPermission(Manifest.permission.POST_NOTIFICATIONS));
        call.resolve(result);
    }

    @PluginMethod
    public void notify(PluginCall call) {
        String title = call.getString("title", "NEXORA Wallet");
        String body = call.getString("body", "");
        Integer requestedId = call.getInt("id");
        int id = requestedId != null
                ? requestedId
                : (int) (System.currentTimeMillis() & 0x3fffffff) + 100_000;
        if (id == WalletNotifications.SERVICE_NOTIFICATION_ID) id++;
        boolean ok = WalletNotifications.showTransaction(
                getContext(),
                title == null ? "NEXORA Wallet" : title,
                body == null ? "" : body,
                id);
        JSObject result = new JSObject();
        result.put("ok", ok);
        call.resolve(result);
    }

    // ------------------------------------------------------------------
    // Foreground service relay
    // ------------------------------------------------------------------

    @PluginMethod
    public void setBackgroundService(PluginCall call) {
        Boolean enabled = call.getBoolean("enabled", false);
        JSObject result = new JSObject();
        if (enabled != null && enabled) {
            String relayUrl = call.getString("relayUrl", "");
            if (relayUrl == null || relayUrl.trim().isEmpty()) {
                result.put("ok", false);
                result.put("error", "URL relay kosong");
                call.resolve(result);
                return;
            }
            String error = RelayService.start(getContext(), relayUrl.trim());
            result.put("ok", error == null);
            if (error != null) result.put("error", error);
        } else {
            RelayService.stop(getContext());
            result.put("ok", true);
        }
        call.resolve(result);
    }

    @PluginMethod
    public void backgroundStatus(PluginCall call) {
        JSObject result = new JSObject();
        result.put("running", RelayService.isRunning());
        result.put("relayConnected",
                RelayClient.get(getContext()).isConnected());
        call.resolve(result);
    }

    // ------------------------------------------------------------------
    // File backup (.nexorabackup) via SAF
    // ------------------------------------------------------------------

    @PluginMethod
    public void saveBackupFile(PluginCall call) {
        String filename = sanitizeBackupFilename(call.getString("filename", ""));
        String contentBase64 = call.getString("contentBase64", "");
        if (contentBase64 == null || contentBase64.trim().isEmpty()) {
            resolveSaveError(call, "Isi file backup kosong");
            return;
        }
        final byte[] bytes;
        try {
            bytes = Base64.decode(contentBase64, Base64.DEFAULT);
        } catch (IllegalArgumentException e) {
            resolveSaveError(call, "Isi file backup tidak valid (base64 rusak)");
            return;
        }
        if (bytes.length == 0) {
            resolveSaveError(call, "Isi file backup kosong");
            return;
        }
        if (bytes.length > MAX_BACKUP_BYTES) {
            resolveSaveError(call, "File backup terlalu besar (maksimal 5 MB)");
            return;
        }
        if (pendingBackupBytes != null) {
            resolveSaveError(call, "Operasi file lain sedang berjalan");
            return;
        }
        pendingBackupBytes = bytes;
        pendingBackupFilename = filename;

        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("application/octet-stream");
        intent.putExtra(Intent.EXTRA_TITLE, filename);
        try {
            startActivityForResult(call, intent, "saveBackupCallback");
        } catch (ActivityNotFoundException e) {
            // Perangkat tanpa provider SAF: bagikan lewat share sheet.
            shareBackupFallback(call);
        }
    }

    @ActivityCallback
    private void saveBackupCallback(PluginCall call, ActivityResult activityResult) {
        final byte[] bytes = pendingBackupBytes;
        pendingBackupBytes = null;
        pendingBackupFilename = null;
        if (call == null) return;
        Uri uri = activityResult.getData() != null
                ? activityResult.getData().getData()
                : null;
        if (activityResult.getResultCode() != Activity.RESULT_OK || uri == null) {
            resolveSaveError(call, "Penyimpanan file backup dibatalkan");
            return;
        }
        if (bytes == null) {
            // Proses sempat mati saat pemilih file terbuka.
            resolveSaveError(call,
                    "Data backup hilang karena aplikasi dimulai ulang. Coba lagi.");
            return;
        }
        new Thread(() -> {
            try (OutputStream output =
                         getContext().getContentResolver().openOutputStream(uri, "wt")) {
                if (output == null) throw new IllegalStateException("stream kosong");
                output.write(bytes);
                output.flush();
                JSObject result = new JSObject();
                result.put("ok", true);
                call.resolve(result);
            } catch (Exception e) {
                resolveSaveError(call,
                        "Gagal menulis file backup: " + e.getMessage());
            }
        }, "nexora-backup-save").start();
    }

    private void shareBackupFallback(PluginCall call) {
        final byte[] bytes = pendingBackupBytes;
        final String filename = pendingBackupFilename;
        pendingBackupBytes = null;
        pendingBackupFilename = null;
        FragmentActivity activity = getActivity();
        if (bytes == null || activity == null) {
            resolveSaveError(call, "Tidak ada aplikasi untuk menyimpan file");
            return;
        }
        try {
            File dir = new File(getContext().getCacheDir(), "backup");
            if (!dir.exists() && !dir.mkdirs()) {
                throw new IllegalStateException("folder cache tidak dapat dibuat");
            }
            File file = new File(dir, filename);
            try (FileOutputStream output = new FileOutputStream(file)) {
                output.write(bytes);
            }
            Uri uri = FileProvider.getUriForFile(
                    getContext(),
                    getContext().getPackageName() + ".fileprovider",
                    file);
            Intent send = new Intent(Intent.ACTION_SEND);
            send.setType("application/octet-stream");
            send.putExtra(Intent.EXTRA_STREAM, uri);
            send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            activity.startActivity(
                    Intent.createChooser(send, "Bagikan file backup"));
            JSObject result = new JSObject();
            result.put("ok", true);
            call.resolve(result);
        } catch (Exception e) {
            resolveSaveError(call,
                    "Gagal membagikan file backup: " + e.getMessage());
        }
    }

    @PluginMethod
    public void pickBackupFile(PluginCall call) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        // Ekstensi .nexorabackup tidak punya MIME terdaftar,
        // jadi semua file boleh dipilih; isi divalidasi Rust.
        intent.setType("*/*");
        try {
            startActivityForResult(call, intent, "pickBackupCallback");
        } catch (ActivityNotFoundException e) {
            JSObject result = new JSObject();
            result.put("error",
                    "Tidak ada aplikasi pemilih file di perangkat ini");
            call.resolve(result);
        }
    }

    @ActivityCallback
    private void pickBackupCallback(PluginCall call, ActivityResult activityResult) {
        if (call == null) return;
        Uri uri = activityResult.getData() != null
                ? activityResult.getData().getData()
                : null;
        if (activityResult.getResultCode() != Activity.RESULT_OK || uri == null) {
            JSObject result = new JSObject();
            result.put("cancelled", true);
            call.resolve(result);
            return;
        }
        new Thread(() -> {
            try {
                String filename = queryDisplayName(uri);
                byte[] bytes = readLimited(uri);
                if (bytes == null) {
                    JSObject result = new JSObject();
                    result.put("error", "File terlalu besar (maksimal 5 MB). "
                            + "File backup NEXORA biasanya jauh lebih kecil.");
                    call.resolve(result);
                    return;
                }
                JSObject result = new JSObject();
                result.put("filename", filename);
                result.put("contentBase64",
                        Base64.encodeToString(bytes, Base64.NO_WRAP));
                call.resolve(result);
            } catch (Exception e) {
                JSObject result = new JSObject();
                result.put("error", "Gagal membaca file: " + e.getMessage());
                call.resolve(result);
            }
        }, "nexora-backup-pick").start();
    }

    /** Baca file maksimal MAX_BACKUP_BYTES; null bila melebihi batas. */
    private byte[] readLimited(Uri uri) throws Exception {
        try (InputStream input =
                     getContext().getContentResolver().openInputStream(uri)) {
            if (input == null) throw new IllegalStateException("stream kosong");
            ByteArrayOutputStream buffer = new ByteArrayOutputStream();
            byte[] chunk = new byte[16 * 1024];
            int total = 0;
            int read;
            while ((read = input.read(chunk)) != -1) {
                total += read;
                if (total > MAX_BACKUP_BYTES) return null;
                buffer.write(chunk, 0, read);
            }
            return buffer.toByteArray();
        }
    }

    private String queryDisplayName(Uri uri) {
        try (Cursor cursor = getContext().getContentResolver().query(
                uri, new String[]{OpenableColumns.DISPLAY_NAME},
                null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                String name = cursor.getString(0);
                if (name != null && !name.trim().isEmpty()) return name;
            }
        } catch (Exception ignored) {
            // Pakai fallback di bawah.
        }
        String lastSegment = uri.getLastPathSegment();
        return lastSegment != null ? lastSegment : "backup.nexorabackup";
    }

    private static String sanitizeBackupFilename(String filename) {
        String cleaned = filename == null ? "" : filename.trim()
                .replaceAll("[/\\\\:*?\"<>|]", "_");
        if (cleaned.isEmpty()) cleaned = "nexora-wallet";
        if (!cleaned.toLowerCase().endsWith(".nexorabackup")) {
            cleaned = cleaned + ".nexorabackup";
        }
        return cleaned;
    }

    private void resolveSaveError(PluginCall call, String message) {
        JSObject result = new JSObject();
        result.put("ok", false);
        result.put("error", message);
        call.resolve(result);
    }

    private boolean hasAndroidPermission(String permission) {
        return ContextCompat.checkSelfPermission(getContext(), permission)
                == PackageManager.PERMISSION_GRANTED;
    }
}
