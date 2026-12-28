package com.fazax.nexora.wallet;

import android.content.Context;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.concurrent.TimeUnit;

import okhttp3.OkHttpClient;
import okhttp3.Request;
import okhttp3.Response;
import okhttp3.WebSocket;
import okhttp3.WebSocketListener;

/**
 * Klien relay MCP outbound: HP konek WSS ke Cloudflare Worker,
 * mendaftarkan hash token MCP, dan meneruskan request JSON-RPC
 * ke Rust (nativeCommand mcp_handle). Token plaintext dan payload
 * tidak pernah di-log.
 *
 * Reconnect otomatis dengan backoff selama wantConnected. Callback
 * dari socket lama (sudah diganti/ditutup) diabaikan berdasarkan
 * identitas socket + generation, supaya tidak ada socket duplikat
 * atau reconnect berlipat saat start/stop cepat atau jaringan flap.
 */
public final class RelayClient {
    private static RelayClient instance;

    /** Dipakai RelayService untuk memperbarui teks notifikasi persisten. */
    public interface StatusListener {
        void onRelayStatusChanged(boolean connected);
    }

    private final Context context;
    private final OkHttpClient client;
    private WebSocket socket;
    private String relayUrl;
    private volatile boolean wantConnected = false;
    private volatile boolean connected = false;
    private volatile String lastError = "";
    private volatile StatusListener statusListener;
    private int reconnectAttempt = 0;
    private boolean reconnectScheduled = false;
    private int generation = 0;
    private Thread pingThread;

    private RelayClient(Context context) {
        this.context = context.getApplicationContext();
        this.client = new OkHttpClient.Builder()
                .connectTimeout(15, TimeUnit.SECONDS)
                .readTimeout(0, TimeUnit.MILLISECONDS)
                .pingInterval(30, TimeUnit.SECONDS)
                .build();
    }

    public static synchronized RelayClient get(Context context) {
        if (instance == null) instance = new RelayClient(context);
        return instance;
    }

    public void setStatusListener(StatusListener listener) {
        statusListener = listener;
    }

    public synchronized void start(String url) {
        if (wantConnected && url != null && url.equals(relayUrl) && socket != null) {
            // Sudah terhubung / sedang menyambung ke URL yang sama:
            // jangan buat socket kedua (mis. relayStart lalu
            // setBackgroundService dengan URL sama).
            return;
        }
        relayUrl = url;
        wantConnected = true;
        reconnectAttempt = 0;
        generation++;
        if (socket != null) {
            socket.close(1000, "diganti koneksi baru");
            socket = null;
        }
        boolean wasConnected = connected;
        connected = false;
        stopPing();
        connectLocked();
        if (wasConnected) notifyStatus(false);
    }

    public synchronized void stop() {
        wantConnected = false;
        generation++;
        boolean wasConnected = connected;
        connected = false;
        if (socket != null) {
            socket.close(1000, "ditutup pengguna");
            socket = null;
        }
        stopPing();
        if (wasConnected) notifyStatus(false);
    }

    public boolean isConnected() {
        return connected;
    }

    public String lastError() {
        return lastError;
    }

    private void notifyStatus(boolean nowConnected) {
        StatusListener listener = statusListener;
        if (listener != null) {
            try {
                listener.onRelayStatusChanged(nowConnected);
            } catch (Exception ignored) {
                // Listener (notifikasi service) tidak boleh
                // mengganggu koneksi relay.
            }
        }
    }

    /** Ubah URL relay https://host/mcp menjadi wss://host/relay/connect. */
    static String toWebSocketUrl(String url) {
        String trimmed = url.trim();
        if (trimmed.startsWith("wss://") || trimmed.startsWith("ws://")) {
            return trimmed;
        }
        String withoutScheme = trimmed
                .replaceFirst("^https://", "")
                .replaceFirst("^http://", "");
        int slash = withoutScheme.indexOf('/');
        String host = slash >= 0 ? withoutScheme.substring(0, slash) : withoutScheme;
        boolean secure = !trimmed.startsWith("http://");
        return (secure ? "wss://" : "ws://") + host + "/relay/connect";
    }

    /** Pemanggil wajib memegang lock RelayClient.this. */
    private void connectLocked() {
        if (!wantConnected || relayUrl == null) return;
        final String wsUrl = toWebSocketUrl(relayUrl);
        final Request request;
        try {
            request = new Request.Builder().url(wsUrl).build();
        } catch (IllegalArgumentException e) {
            lastError = "URL relay tidak valid: " + relayUrl;
            scheduleReconnectLocked();
            return;
        }
        socket = client.newWebSocket(request, new WebSocketListener() {
            @Override
            public void onOpen(WebSocket webSocket, Response response) {
                synchronized (RelayClient.this) {
                    if (webSocket != socket || !wantConnected) {
                        webSocket.close(1000, "socket lama");
                        return;
                    }
                    connected = true;
                    lastError = "";
                    reconnectAttempt = 0;
                }
                registerHashes(webSocket);
                startPing(webSocket);
                notifyStatus(true);
            }

            @Override
            public void onMessage(WebSocket webSocket, String text) {
                handleMessage(webSocket, text);
            }

            @Override
            public void onFailure(WebSocket webSocket, Throwable t, Response response) {
                onSocketDown(webSocket, "Koneksi relay gagal: " + t.getMessage());
            }

            @Override
            public void onClosed(WebSocket webSocket, int code, String reason) {
                onSocketDown(webSocket, "Relay terputus (" + code + ")");
            }
        });
    }

    private void onSocketDown(WebSocket webSocket, String error) {
        boolean notify;
        synchronized (this) {
            if (webSocket != socket) return; // socket lama, abaikan
            socket = null;
            notify = connected;
            connected = false;
            stopPing();
            if (wantConnected) {
                lastError = error;
                scheduleReconnectLocked();
            }
        }
        if (notify) notifyStatus(false);
    }

    private void registerHashes(WebSocket webSocket) {
        try {
            String reply = WalletNative.command(context, "{\"cmd\":\"mcp_registration\"}");
            JSONObject parsed = new JSONObject(reply);
            JSONArray hashes = parsed.optJSONArray("hashes");
            JSONArray revoked = parsed.optJSONArray("revoked_hashes");
            JSONObject register = new JSONObject();
            register.put("type", "register");
            register.put("token_hashes", hashes == null ? new JSONArray() : hashes);
            register.put("device_label", "Android");
            webSocket.send(register.toString());
            if (revoked != null && revoked.length() > 0) {
                JSONObject revoke = new JSONObject();
                revoke.put("type", "revoke");
                revoke.put("token_hashes", revoked);
                webSocket.send(revoke.toString());
            }
        } catch (Exception e) {
            lastError = "Registrasi token ke relay gagal: " + e.getMessage();
        }
    }

    private void handleMessage(WebSocket webSocket, String text) {
        // Eksekusi MCP bisa memanggil RPC (get_balance) — jangan di
        // thread WebSocket reader.
        new Thread(() -> {
            try {
                JSONObject message = new JSONObject(text);
                String type = message.optString("type");
                if ("mcp_request".equals(type)) {
                    String id = message.optString("id");
                    JSONObject payload = message.optJSONObject("payload");
                    JSONObject command = new JSONObject();
                    command.put("cmd", "mcp_handle");
                    command.put("payload", payload == null ? new JSONObject() : payload);
                    String reply = WalletNative.command(context, command.toString());
                    JSONObject parsed = new JSONObject(reply);
                    JSONObject response = new JSONObject();
                    response.put("type", "mcp_response");
                    response.put("id", id);
                    JSONObject result = parsed.optJSONObject("result");
                    if (result != null) {
                        response.put("payload", result);
                    } else {
                        JSONObject errorPayload = new JSONObject();
                        errorPayload.put("jsonrpc", "2.0");
                        errorPayload.put("id", JSONObject.NULL);
                        JSONObject error = new JSONObject();
                        error.put("code", -32000);
                        error.put("message", parsed.optString("error", "Error native"));
                        errorPayload.put("error", error);
                        response.put("payload", errorPayload);
                    }
                    webSocket.send(response.toString());
                }
                // registered/pong: tidak perlu aksi.
            } catch (Exception e) {
                lastError = "Pesan relay tidak dapat diproses: " + e.getMessage();
            }
        }, "nexora-relay-mcp").start();
    }

    private synchronized void startPing(WebSocket webSocket) {
        stopPing();
        final int pingGeneration = generation;
        pingThread = new Thread(() -> {
            while (wantConnected && connected && pingGeneration == generation) {
                try {
                    Thread.sleep(25_000);
                } catch (InterruptedException e) {
                    return;
                }
                if (wantConnected && connected && pingGeneration == generation) {
                    webSocket.send("{\"type\":\"ping\"}");
                }
            }
        }, "nexora-relay-ping");
        pingThread.setDaemon(true);
        pingThread.start();
    }

    private void stopPing() {
        if (pingThread != null) {
            pingThread.interrupt();
            pingThread = null;
        }
    }

    /** Pemanggil wajib memegang lock RelayClient.this. */
    private void scheduleReconnectLocked() {
        if (!wantConnected || reconnectScheduled) return;
        reconnectScheduled = true;
        reconnectAttempt++;
        final long delayMs = Math.min(60_000L, 2_000L << Math.min(reconnectAttempt, 5));
        final int reconnectGeneration = generation;
        Thread thread = new Thread(() -> {
            try {
                Thread.sleep(delayMs);
            } catch (InterruptedException ignored) {
                synchronized (RelayClient.this) {
                    reconnectScheduled = false;
                }
                return;
            }
            synchronized (RelayClient.this) {
                reconnectScheduled = false;
                // Batal bila stop/start terjadi selama menunggu.
                if (reconnectGeneration == generation
                        && wantConnected && !connected && socket == null) {
                    connectLocked();
                }
            }
        }, "nexora-relay-reconnect");
        thread.setDaemon(true);
        thread.start();
    }
}
