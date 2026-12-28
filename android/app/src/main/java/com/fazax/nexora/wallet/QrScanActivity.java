package com.fazax.nexora.wallet;

import android.content.Intent;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.media.Image;
import android.os.Bundle;
import android.view.Gravity;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.TextView;

import androidx.annotation.OptIn;
import androidx.appcompat.app.AppCompatActivity;
import androidx.camera.core.CameraSelector;
import androidx.camera.core.ExperimentalGetImage;
import androidx.camera.core.ImageAnalysis;
import androidx.camera.core.ImageProxy;
import androidx.camera.core.Preview;
import androidx.camera.lifecycle.ProcessCameraProvider;
import androidx.camera.view.PreviewView;
import androidx.core.content.ContextCompat;

import com.google.common.util.concurrent.ListenableFuture;
import com.google.mlkit.vision.barcode.BarcodeScanner;
import com.google.mlkit.vision.barcode.BarcodeScannerOptions;
import com.google.mlkit.vision.barcode.BarcodeScanning;
import com.google.mlkit.vision.barcode.common.Barcode;
import com.google.mlkit.vision.common.InputImage;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Pemindai QR kamera (CameraX + ML Kit barcode scanning bundled,
 * tanpa Play Services / layanan berbayar). Hanya format QR,
 * hasil pertama langsung dikembalikan sebagai teks mentah.
 * Gambar kamera tidak pernah disimpan.
 *
 * Hasil ke WalletPlugin:
 * - RESULT_OK + EXTRA_QR_TEXT  : teks QR terbaca
 * - RESULT_OK + EXTRA_QR_ERROR : kamera gagal dibuka
 * - RESULT_CANCELED            : pengguna membatalkan
 */
public class QrScanActivity extends AppCompatActivity {
    static final String EXTRA_QR_TEXT = "qr_text";
    static final String EXTRA_QR_ERROR = "qr_error";

    private final AtomicBoolean delivered = new AtomicBoolean(false);
    private ExecutorService analysisExecutor;
    private BarcodeScanner scanner;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // Konsisten dengan MainActivity: cegah screenshot layar
        // yang mungkin menampilkan alamat/kode pembayaran.
        getWindow().setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE);

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);

        PreviewView previewView = new PreviewView(this);
        // TextureView (COMPATIBLE) supaya FLAG_SECURE tidak membuat
        // preview hitam di sebagian perangkat.
        previewView.setImplementationMode(PreviewView.ImplementationMode.COMPATIBLE);
        previewView.setScaleType(PreviewView.ScaleType.FILL_CENTER);
        root.addView(previewView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));

        TextView hint = new TextView(this);
        hint.setText("Arahkan kamera ke kode QR");
        hint.setTextColor(Color.WHITE);
        hint.setTextSize(16);
        hint.setGravity(Gravity.CENTER);
        hint.setShadowLayer(6f, 0f, 2f, Color.BLACK);
        FrameLayout.LayoutParams hintParams = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
        hintParams.gravity = Gravity.TOP | Gravity.CENTER_HORIZONTAL;
        hintParams.topMargin = dp(56);
        hintParams.leftMargin = dp(24);
        hintParams.rightMargin = dp(24);
        root.addView(hint, hintParams);

        android.view.View frame = new android.view.View(this);
        GradientDrawable frameBackground = new GradientDrawable();
        frameBackground.setShape(GradientDrawable.RECTANGLE);
        frameBackground.setColor(Color.TRANSPARENT);
        frameBackground.setStroke(dp(3), 0xFFFF7A1A);
        frameBackground.setCornerRadius(dp(24));
        frame.setBackground(frameBackground);
        FrameLayout.LayoutParams frameParams = new FrameLayout.LayoutParams(dp(260), dp(260));
        frameParams.gravity = Gravity.CENTER;
        root.addView(frame, frameParams);

        Button cancelButton = new Button(this);
        cancelButton.setText("Batal");
        cancelButton.setOnClickListener(view -> {
            setResult(RESULT_CANCELED);
            finish();
        });
        FrameLayout.LayoutParams cancelParams = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
        cancelParams.gravity = Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL;
        cancelParams.bottomMargin = dp(48);
        root.addView(cancelButton, cancelParams);

        setContentView(root);

        BarcodeScannerOptions options = new BarcodeScannerOptions.Builder()
                .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
                .build();
        scanner = BarcodeScanning.getClient(options);
        analysisExecutor = Executors.newSingleThreadExecutor();
        startCamera(previewView);
    }

    private void startCamera(PreviewView previewView) {
        ListenableFuture<ProcessCameraProvider> future =
                ProcessCameraProvider.getInstance(this);
        future.addListener(() -> {
            try {
                ProcessCameraProvider provider = future.get();
                Preview preview = new Preview.Builder().build();
                preview.setSurfaceProvider(previewView.getSurfaceProvider());

                ImageAnalysis analysis = new ImageAnalysis.Builder()
                        .setBackpressureStrategy(
                                ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build();
                analysis.setAnalyzer(analysisExecutor, this::analyze);

                provider.unbindAll();
                provider.bindToLifecycle(
                        this,
                        CameraSelector.DEFAULT_BACK_CAMERA,
                        preview,
                        analysis);
            } catch (Exception e) {
                finishWithError("Kamera tidak dapat dibuka. "
                        + "Pastikan kamera tidak sedang dipakai aplikasi lain, "
                        + "lalu coba lagi.");
            }
        }, ContextCompat.getMainExecutor(this));
    }

    @OptIn(markerClass = ExperimentalGetImage.class)
    private void analyze(ImageProxy imageProxy) {
        if (delivered.get()) {
            imageProxy.close();
            return;
        }
        Image mediaImage = imageProxy.getImage();
        if (mediaImage == null) {
            imageProxy.close();
            return;
        }
        InputImage input = InputImage.fromMediaImage(
                mediaImage, imageProxy.getImageInfo().getRotationDegrees());
        scanner.process(input)
                .addOnSuccessListener(barcodes -> {
                    for (Barcode barcode : barcodes) {
                        String rawValue = barcode.getRawValue();
                        if (rawValue != null && !rawValue.isEmpty()
                                && delivered.compareAndSet(false, true)) {
                            runOnUiThread(() -> finishWithText(rawValue));
                            break;
                        }
                    }
                })
                .addOnCompleteListener(task -> imageProxy.close());
    }

    private void finishWithText(String text) {
        if (isFinishing()) return;
        Intent data = new Intent();
        data.putExtra(EXTRA_QR_TEXT, text);
        setResult(RESULT_OK, data);
        finish();
    }

    private void finishWithError(String message) {
        if (isFinishing()) return;
        if (!delivered.compareAndSet(false, true)) return;
        Intent data = new Intent();
        data.putExtra(EXTRA_QR_ERROR, message);
        setResult(RESULT_OK, data);
        finish();
    }

    @Override
    protected void onDestroy() {
        if (analysisExecutor != null) analysisExecutor.shutdown();
        if (scanner != null) scanner.close();
        super.onDestroy();
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }
}
