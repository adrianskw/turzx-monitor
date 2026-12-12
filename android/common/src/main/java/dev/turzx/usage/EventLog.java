package dev.turzx.usage;

import android.content.Context;
import android.util.Log;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * A small on-device event log for timing and debugging the desktop -> phone -> watch chain.
 * Each event is one tab-separated line in {@code files/events.log}: wall-clock millis, component,
 * event, then {@code key=value} fields. At 1 MB the file rotates to {@code events.1.log}, so a
 * device keeps at most ~2 MB: about four days at the 1-minute cadence. Events also go to logcat
 * under {@code TurzxEvent}. {@code scripts/device_log.py} pulls both devices' logs and merges them.
 * Never log the pairing code, token, or snapshot body.
 */
final class EventLog {
    static final String FILE = "events.log";
    static final String OLD_FILE = "events.1.log";
    private static final long MAX_BYTES = 1024 * 1024;
    private static final ExecutorService WRITER = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "turzx-events");
        thread.setDaemon(true);
        return thread;
    });

    /** {@code fields} are key, value pairs. */
    static void log(Context context, String component, String event, Object... fields) {
        String text = formatLine(System.currentTimeMillis(), component, event, fields);
        Log.d("TurzxEvent", text);
        Context app = context.getApplicationContext();
        WRITER.execute(() -> append(app.getFilesDir(), text));
    }

    static String formatLine(long at, String component, String event, Object... fields) {
        StringBuilder line = new StringBuilder(96).append(at).append('\t').append(component)
                .append('\t').append(event);
        for (int i = 0; i + 1 < fields.length; i += 2) {
            line.append('\t').append(fields[i]).append('=').append(clean(fields[i + 1]));
        }
        return line.toString();
    }

    /** Milliseconds since {@code at}, or -1 for a missing timestamp. */
    static long age(long at) {
        return at <= 0 ? -1 : System.currentTimeMillis() - at;
    }

    static String clean(Object value) {
        String text = String.valueOf(value);
        if (text.length() > 160) {
            text = text.substring(0, 160);
        }
        return text.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ');
    }

    private static void append(File dir, String line) {
        append(dir, line, MAX_BYTES);
    }

    static void append(File dir, String line, long maxBytes) {
        File file = new File(dir, FILE);
        try {
            if (file.length() > maxBytes) {
                File oldFile = new File(dir, OLD_FILE);
                if (oldFile.exists() && !oldFile.delete()) {
                    return;
                }
                if (!file.renameTo(oldFile)) {
                    return;
                }
            }
            try (FileOutputStream out = new FileOutputStream(file, true)) {
                out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
            }
        } catch (IOException ignored) {
            // A full disk only loses diagnostics.
        }
    }

    private EventLog() {}
}
