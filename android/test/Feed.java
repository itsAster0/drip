package drip.test;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;

/** Another app's provider for share tests: a good image, a PDF, a huge file, a broken pipe and a pipe that never ends. */
public class Feed extends ContentProvider {
    private static final byte[] PNG = new byte[] {
        (byte) 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, (byte) 0x90, 0x77, 0x53,
        (byte) 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x78, (byte) 0x9C, 0x63, (byte) 0xF8, (byte) 0xCF,
        (byte) 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, (byte) 0xC9, (byte) 0xFE, (byte) 0x92, (byte) 0xEF, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, (byte) 0xAE, 0x42, 0x60, (byte) 0x82,
    };

    private static String part(Uri uri) {
        return uri.getPathSegments().size() == 1 ? uri.getPathSegments().get(0) : null;
    }

    private static String name(Uri uri) {
        String part = part(uri);
        if ("image".equals(part)) return "photo.png";
        if ("good".equals(part)) return "feed.pdf";
        if ("big".equals(part)) return "big.pdf";
        if ("three".equals(part)) return "three.pdf";
        if ("broken".equals(part)) return "broken.pdf";
        if ("endless".equals(part)) return "endless.pdf";
        return null;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        String part = part(uri);
        if ("image".equals(part)) return "image/png";
        if ("good".equals(part) || "big".equals(part) || "three".equals(part) || "broken".equals(part) || "endless".equals(part)) return "application/pdf";
        return null;
    }

    private static File bytes(Context context, String name, byte[] data) throws IOException {
        File file = new File(context.getCacheDir(), name);
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(data);
        }
        return file;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException();
        Context context = getContext();
        if (context == null) throw new FileNotFoundException();
        String part = part(uri);
        try {
            if ("image".equals(part)) return ParcelFileDescriptor.open(bytes(context, "feed-image", PNG), ParcelFileDescriptor.MODE_READ_ONLY);
            if ("good".equals(part)) return ParcelFileDescriptor.open(bytes(context, "feed-good", "hello file".getBytes("UTF-8")), ParcelFileDescriptor.MODE_READ_ONLY);
            if ("big".equals(part)) return ParcelFileDescriptor.open(bytes(context, "feed-big", new byte[2 * 1024 * 1024]), ParcelFileDescriptor.MODE_READ_ONLY);
            if ("three".equals(part)) return ParcelFileDescriptor.open(bytes(context, "feed-three", new byte[3000]), ParcelFileDescriptor.MODE_READ_ONLY);
            if ("broken".equals(part)) {
                final ParcelFileDescriptor[] pair = ParcelFileDescriptor.createReliablePipe();
                final ParcelFileDescriptor write = pair[1];
                Thread thread = new Thread(() -> {
                    try {
                        ParcelFileDescriptor.AutoCloseOutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(write);
                        out.write(new byte[100000]);
                        out.flush();
                        write.closeWithError("broken");
                    } catch (Exception ignored) {
                    }
                });
                thread.setDaemon(true);
                thread.start();
                return pair[0];
            }
            if ("endless".equals(part)) {
                final ParcelFileDescriptor[] pair = ParcelFileDescriptor.createReliablePipe();
                final ParcelFileDescriptor write = pair[1];
                Thread thread = new Thread(() -> {
                    try {
                        ParcelFileDescriptor.AutoCloseOutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(write);
                        byte[] block = new byte[64 * 1024];
                        while (true) out.write(block);
                    } catch (Exception ignored) {
                    }
                });
                thread.setDaemon(true);
                thread.start();
                return pair[0];
            }
        } catch (IOException error) {
            throw new FileNotFoundException();
        }
        throw new FileNotFoundException();
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        String[] names = projection != null ? projection : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor rows = new MatrixCursor(names);
        String name = name(uri);
        Context context = getContext();
        if (name == null || context == null) return rows;
        String part = part(uri);
        Long size = null;
        if ("image".equals(part)) size = (long) PNG.length;
        else if ("good".equals(part)) size = 10L;
        else if ("big".equals(part)) size = 2L * 1024 * 1024;
        else if ("three".equals(part)) size = 3000L;
        Object[] values = new Object[names.length];
        for (int at = 0; at < names.length; at++) {
            if (OpenableColumns.DISPLAY_NAME.equals(names[at])) values[at] = name;
            else if (OpenableColumns.SIZE.equals(names[at])) values[at] = size;
            else values[at] = null;
        }
        rows.addRow(values);
        return rows;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException();
    }
}
