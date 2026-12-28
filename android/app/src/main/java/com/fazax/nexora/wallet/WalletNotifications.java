package com.fazax.nexora.wallet;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;

import androidx.core.app.NotificationCompat;
import androidx.core.app.NotificationManagerCompat;
import androidx.core.content.ContextCompat;

/**
 * Channel + builder notifikasi NEXORA Wallet.
 * - Channel transaksi: notifikasi lokal dari frontend (notify).
 * - Channel relay: notifikasi persisten foreground service, teksnya
 *   jujur mengikuti status koneksi relay MCP.
 * minSdk 26, jadi NotificationChannel selalu tersedia.
 */
final class WalletNotifications {
    static final String CHANNEL_TRANSACTIONS = "nexora_transactions";
    static final String CHANNEL_RELAY_SERVICE = "nexora_relay_service";
    static final int SERVICE_NOTIFICATION_ID = 7101;

    private WalletNotifications() {}

    static void ensureChannels(Context context) {
        NotificationManager manager =
                (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager == null) return;

        NotificationChannel transactions = new NotificationChannel(
                CHANNEL_TRANSACTIONS,
                "Transaksi",
                NotificationManager.IMPORTANCE_DEFAULT);
        transactions.setDescription(
                "Pemberitahuan transaksi dan aktivitas wallet");
        manager.createNotificationChannel(transactions);

        NotificationChannel relay = new NotificationChannel(
                CHANNEL_RELAY_SERVICE,
                "Relay MCP latar belakang",
                NotificationManager.IMPORTANCE_LOW);
        relay.setDescription(
                "Menunjukkan NEXORA Wallet aktif menjaga koneksi relay MCP");
        relay.setShowBadge(false);
        manager.createNotificationChannel(relay);
    }

    static boolean hasNotificationPermission(Context context) {
        if (Build.VERSION.SDK_INT < 33) return true;
        return ContextCompat.checkSelfPermission(
                context, Manifest.permission.POST_NOTIFICATIONS)
                == PackageManager.PERMISSION_GRANTED;
    }

    private static PendingIntent openAppIntent(Context context) {
        Intent intent = new Intent(context, MainActivity.class);
        intent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP
                | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        return PendingIntent.getActivity(
                context, 0, intent,
                PendingIntent.FLAG_UPDATE_CURRENT
                        | PendingIntent.FLAG_IMMUTABLE);
    }

    /**
     * Tampilkan notifikasi transaksi. Mengembalikan false bila izin
     * notifikasi belum diberikan / notifikasi dimatikan pengguna,
     * supaya frontend bisa meminta izin dulu (tidak pura-pura terkirim).
     */
    static boolean showTransaction(Context context, String title, String body, int id) {
        if (!hasNotificationPermission(context)) return false;
        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) {
            return false;
        }
        ensureChannels(context);
        Notification notification = new NotificationCompat.Builder(
                context, CHANNEL_TRANSACTIONS)
                .setSmallIcon(R.drawable.ic_stat_wallet)
                .setColor(0xFFFF7A1A)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(new NotificationCompat.BigTextStyle().bigText(body))
                .setContentIntent(openAppIntent(context))
                .setAutoCancel(true)
                .setPriority(NotificationCompat.PRIORITY_DEFAULT)
                .build();
        try {
            NotificationManagerCompat.from(context).notify(id, notification);
            return true;
        } catch (SecurityException e) {
            return false;
        }
    }

    /** Notifikasi persisten foreground service; status relay apa adanya. */
    static Notification buildServiceNotification(Context context, boolean relayConnected) {
        ensureChannels(context);
        Intent stopIntent = new Intent(context, RelayService.StopReceiver.class);
        stopIntent.setAction(RelayService.ACTION_STOP);
        PendingIntent stopPendingIntent = PendingIntent.getBroadcast(
                context, 1, stopIntent,
                PendingIntent.FLAG_UPDATE_CURRENT
                        | PendingIntent.FLAG_IMMUTABLE);
        return new NotificationCompat.Builder(context, CHANNEL_RELAY_SERVICE)
                .setSmallIcon(R.drawable.ic_stat_wallet)
                .setColor(0xFFFF7A1A)
                .setContentTitle("NEXORA Wallet aktif")
                .setContentText(relayConnected
                        ? "Relay MCP terhubung"
                        : "Relay MCP terputus")
                .setContentIntent(openAppIntent(context))
                .addAction(0, "Stop", stopPendingIntent)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .build();
    }
}
