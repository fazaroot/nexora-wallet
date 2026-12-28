package com.fazax.nexora.wallet;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

import androidx.core.content.ContextCompat;

/**
 * Foreground service opsional (opt-in dari frontend) yang menjaga
 * proses + koneksi relay MCP tetap hidup saat aplikasi di latar
 * belakang. Notifikasi persisten menunjukkan status relay apa
 * adanya dan menyediakan aksi Stop.
 *
 * Batas jujur:
 * - Tidak ada boot receiver: setelah reboot tidak auto-start,
 *   pengguna menyalakan lagi dari aplikasi.
 * - HyperOS/Android tetap bisa membunuh proses (baterai agresif);
 *   service ini mengurangi risiko, bukan jaminan mutlak.
 * - Android 15 membatasi foreground service tipe dataSync sekitar
 *   6 jam kumulatif di latar belakang per 24 jam; saat batas kena,
 *   sistem memanggil onTimeout dan service berhenti (relay tidak
 *   diputus paksa, backgroundStatus melaporkan running=false).
 */
public class RelayService extends Service {
    static final String ACTION_STOP = "com.fazax.nexora.wallet.action.STOP_RELAY_SERVICE";
    private static final String EXTRA_RELAY_URL = "relay_url";
    private static final String PREFS = "nexora_background";
    private static final String PREF_ENABLED = "enabled";
    private static final String PREF_RELAY_URL = "relay_url";

    private static volatile boolean running = false;

    private final RelayClient.StatusListener statusListener =
            connected -> updateNotification();

    public static boolean isRunning() {
        return running;
    }

    /**
     * Mulai service + relay. Mengembalikan null bila permintaan
     * diterima sistem, atau pesan error Bahasa Indonesia.
     * Harus dipanggil saat aplikasi di foreground (aturan Android
     * 12+ untuk start foreground service).
     */
    public static String start(Context context, String relayUrl) {
        Context appContext = context.getApplicationContext();
        appContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(PREF_ENABLED, true)
                .putString(PREF_RELAY_URL, relayUrl)
                .apply();
        Intent intent = new Intent(appContext, RelayService.class);
        intent.putExtra(EXTRA_RELAY_URL, relayUrl);
        try {
            ContextCompat.startForegroundService(appContext, intent);
            return null;
        } catch (Exception e) {
            // Termasuk ForegroundServiceStartNotAllowedException
            // (Android 12+) bila dipanggil dari latar belakang.
            appContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                    .edit()
                    .putBoolean(PREF_ENABLED, false)
                    .apply();
            return "Service latar belakang tidak dapat dimulai. "
                    + "Buka aplikasi NEXORA Wallet lalu coba lagi.";
        }
    }

    /** Hentikan service + relay (dari frontend atau aksi Stop notifikasi). */
    public static void stop(Context context) {
        Context appContext = context.getApplicationContext();
        appContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(PREF_ENABLED, false)
                .apply();
        RelayClient.get(appContext).stop();
        running = false;
        appContext.stopService(new Intent(appContext, RelayService.class));
    }

    /** Aksi Stop pada notifikasi persisten. */
    public static class StopReceiver extends BroadcastReceiver {
        @Override
        public void onReceive(Context context, Intent intent) {
            RelayService.stop(context);
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        WalletNotifications.ensureChannels(this);
        RelayClient.get(this).setStatusListener(statusListener);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_STOP.equals(intent.getAction())) {
            RelayService.stop(this);
            stopSelf();
            return START_NOT_STICKY;
        }

        SharedPreferences prefs = getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String relayUrl = intent != null
                ? intent.getStringExtra(EXTRA_RELAY_URL)
                : null;
        if (relayUrl == null || relayUrl.trim().isEmpty()) {
            // Restart oleh sistem (START_STICKY, intent null):
            // pakai URL terakhir hanya bila pengguna memang
            // mengaktifkan service latar belakang.
            if (!prefs.getBoolean(PREF_ENABLED, false)) {
                stopSelf();
                return START_NOT_STICKY;
            }
            relayUrl = prefs.getString(PREF_RELAY_URL, "");
        }
        if (relayUrl == null || relayUrl.trim().isEmpty()) {
            stopSelf();
            return START_NOT_STICKY;
        }
        relayUrl = relayUrl.trim();
        prefs.edit()
                .putBoolean(PREF_ENABLED, true)
                .putString(PREF_RELAY_URL, relayUrl)
                .apply();

        RelayClient relay = RelayClient.get(this);
        Notification notification = WalletNotifications.buildServiceNotification(
                this, relay.isConnected());
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(
                        WalletNotifications.SERVICE_NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(
                        WalletNotifications.SERVICE_NOTIFICATION_ID,
                        notification);
            }
        } catch (Exception e) {
            running = false;
            stopSelf();
            return START_NOT_STICKY;
        }
        running = true;

        relay.start(relayUrl);
        updateNotification();
        return START_STICKY;
    }

    @Override
    public void onTimeout(int startId, int fgsType) {
        // Android 15+: batas waktu dataSync tercapai. Berhenti
        // dengan bersih sebelum sistem memaksa; relay dibiarkan
        // apa adanya dan status dilaporkan jujur ke frontend.
        running = false;
        stopSelf(startId);
    }

    @Override
    public void onDestroy() {
        running = false;
        RelayClient relay = RelayClient.get(this);
        // Lepas listener hanya bila masih milik service ini;
        // setStatusListener(null) aman karena satu-satunya
        // pemakai listener adalah service ini.
        relay.setStatusListener(null);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void updateNotification() {
        if (!running) return;
        NotificationManager manager =
                (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager == null) return;
        try {
            manager.notify(
                    WalletNotifications.SERVICE_NOTIFICATION_ID,
                    WalletNotifications.buildServiceNotification(
                            this, RelayClient.get(this).isConnected()));
        } catch (Exception ignored) {
            // Notifikasi gagal diperbarui tidak boleh mematikan relay.
        }
    }
}
