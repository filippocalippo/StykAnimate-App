package com.stykanimate.app.qa;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Independent provider process in the test APK only. Java is deliberate: AGP puts Kotlin's runtime
 * in the target APK, which this provider does not load. The signed target may read a synthetic
 * sample under three names and write a separate disposable copy, never a path that it supplies.
 * Hold the first handoff until the test
 * releases it, so recreation and the second intent genuinely occur while the first query is open.
 */
public final class TestDocuments extends ContentProvider {
    private final ArrayList<String> queries = new ArrayList<>();
    private volatile CountDownLatch release = new CountDownLatch(1);
    private volatile boolean timedOut;
    private volatile boolean allowSave;
    private final AtomicInteger writes = new AtomicInteger();
    private final AtomicInteger refusals = new AtomicInteger();

    @Override public boolean onCreate() { return true; }

    private void access() {
        int uid = Binder.getCallingUid();
        if (uid == Process.myUid()) return;
        PackageManager pm = getContext().getPackageManager();
        String[] names = pm.getPackagesForUid(uid);
        if (names == null || !Arrays.asList(names).contains("com.stykanimate.app")
                || pm.checkSignatures(Process.myUid(), uid) != PackageManager.SIGNATURE_MATCH) {
            throw new SecurityException("Only the signed app under test can read the sample");
        }
    }

    private String name(Uri uri) {
        access();
        switch (uri.getPath()) {
            case "/one": return "One.styk";
            case "/two": return "Two.styk";
            case "/three": return "Three.styk";
            case "/destination": return "Saved.styk";
            default: throw new IllegalArgumentException("Not a QA document");
        }
    }

    private File sample() { return new File(getContext().getCacheDir(), "qa.styk"); }
    private File destination() { return new File(getContext().getCacheDir(), "qa-result.styk"); }
    private File target(Uri uri) { return "/destination".equals(uri.getPath()) ? destination() : sample(); }

    @Override public String getType(Uri uri) {
        name(uri);
        return "application/octet-stream";
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        String file = name(uri);
        // IncomingFiles' handoff query only. Normal reads can also ask for size and modification time.
        if (projection != null && projection.length == 1 && OpenableColumns.DISPLAY_NAME.equals(projection[0])) {
            synchronized (queries) { queries.add(file); }
            try {
                if (file.equals("One.styk") && !release.await(30, TimeUnit.SECONDS)) timedOut = true;
            } catch (InterruptedException interrupted) {
                Thread.currentThread().interrupt();
                throw new IllegalStateException(interrupted);
            }
        }
        String[] columns = projection != null ? projection : new String[]{OpenableColumns.DISPLAY_NAME};
        MatrixCursor cursor = new MatrixCursor(columns);
        MatrixCursor.RowBuilder row = cursor.newRow();
        for (String column : columns) {
            if (OpenableColumns.DISPLAY_NAME.equals(column)) row.add(file);
            else if (OpenableColumns.SIZE.equals(column)) row.add(target(uri).length());
            else row.add(null);
        }
        return cursor;
    }

    @Override public Bundle call(String method, String arg, Bundle extras) {
        access();
        switch (method) {
            case "reset":
                byte[] data = extras == null ? null : extras.getByteArray("sample");
                if (data == null || data.length < 4 || data.length > 262144
                        || data[0] != 'S' || data[1] != 'T' || data[2] != 'Y' || data[3] != 'K') {
                    throw new IllegalArgumentException("Invalid STYK sample");
                }
                try (FileOutputStream stream = new FileOutputStream(sample())) {
                    stream.write(data);
                } catch (IOException error) {
                    throw new IllegalStateException(error);
                }
                allowSave = false;
                writes.set(0);
                refusals.set(0);
                release.countDown();
                synchronized (queries) { queries.clear(); }
                timedOut = false;
                release = new CountDownLatch(1);
                break;
            case "release": release.countDown(); break;
            case "create":
                try (FileOutputStream stream = new FileOutputStream(destination())) {
                    stream.flush();
                } catch (IOException error) {
                    throw new IllegalStateException(error);
                }
                allowSave = true;
                break;
            case "resume": allowSave = true; break;
            case "finish": allowSave = false; break;
            case "status": break;
            default: throw new IllegalArgumentException("Unknown test command");
        }
        Bundle result = new Bundle();
        synchronized (queries) { result.putStringArrayList("queries", new ArrayList<>(queries)); }
        result.putBoolean("timedOut", timedOut);
        result.putInt("writes", writes.get());
        result.putInt("refusals", refusals.get());
        return result;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        name(uri);
        if ("r".equals(mode)) return ParcelFileDescriptor.open(target(uri), ParcelFileDescriptor.MODE_READ_ONLY);
        if (!"wt".equals(mode) || !"/destination".equals(uri.getPath())) {
            throw new FileNotFoundException("Sample is read-only");
        }
        if (!allowSave) {
            refusals.incrementAndGet();
            throw new SecurityException("The synthetic grant was revoked");
        }
        writes.incrementAndGet();
        return ParcelFileDescriptor.open(destination(), ParcelFileDescriptor.MODE_WRITE_ONLY | ParcelFileDescriptor.MODE_TRUNCATE);
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) { throw new UnsupportedOperationException(); }
}
