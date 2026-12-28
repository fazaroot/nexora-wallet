package com.fazax.nexora.wallet;

import androidx.fragment.app.FragmentActivity;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

import org.json.JSONObject;

/**
 * Plugin Capacitor "NexoraWallet".
 * - command: JSON command ke Rust di background thread.
 * - relay*: koneksi WebSocket relay MCP.
 * - biometric*: unlock opt-in Android Keystore + BiometricPrompt.
 */
@CapacitorPlugin(name = "NexoraWallet")
public class WalletPlugin extends Plugin {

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
}
