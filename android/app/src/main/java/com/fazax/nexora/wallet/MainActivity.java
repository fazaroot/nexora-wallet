package com.fazax.nexora.wallet;

import android.os.Bundle;
import android.view.WindowManager;

import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    @Override
    public void onCreate(Bundle savedInstanceState) {
        registerPlugin(WalletPlugin.class);
        super.onCreate(savedInstanceState);
        // FLAG_SECURE: cegah screenshot/rekam layar & thumbnail recents
        // yang bisa membocorkan mnemonic/saldo.
        getWindow().setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE);
    }
}
