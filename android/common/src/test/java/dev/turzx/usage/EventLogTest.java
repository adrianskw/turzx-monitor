package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

public class EventLogTest {
    @Rule
    public TemporaryFolder tmp = new TemporaryFolder();

    @Test
    public void cleanSanitizesDelimitersAndCapsLength() {
        assertEquals("a b c d", EventLog.clean("a\tb\nc\rd"));
        String longValue = "x".repeat(220);
        assertEquals(160, EventLog.clean(longValue).length());
    }

    @Test
    public void formatLineFormatsTabSeparatedPairsAndIgnoresTrailingOddKey() {
        String line = EventLog.formatLine(12345L, "phone", "fetch.ok",
                "ms", 19, "error", "bad\tline\nhere", "dangling");
        assertEquals("12345\tphone\tfetch.ok\tms=19\terror=bad line here", line);
    }

    @Test
    public void ageReturnsSentinelForNonPositiveTimestamps() {
        assertEquals(-1L, EventLog.age(0L));
        assertEquals(-1L, EventLog.age(-42L));
        long recent = System.currentTimeMillis() - 5_000L;
        long measured = EventLog.age(recent);
        assertTrue("expected non-negative measured age, got " + measured, measured >= 4_000L);
    }

    @Test
    public void appendRotatesExistingOldLogWhenMaxBytesExceeded() throws IOException {
        File dir = tmp.newFolder("events");
        EventLog.append(dir, "first-entry", 10L);
        EventLog.append(dir, "second-entry", 10L);
        File current = new File(dir, EventLog.FILE);
        File rotated = new File(dir, EventLog.OLD_FILE);
        assertTrue(rotated.exists());
        assertEquals("first-entry\n", Files.readString(rotated.toPath(), StandardCharsets.UTF_8));
        assertEquals("second-entry\n", Files.readString(current.toPath(), StandardCharsets.UTF_8));

        // Second rotation must overwrite an already-present events.1.log instead of stalling.
        EventLog.append(dir, "third-entry", 10L);
        assertEquals("second-entry\n", Files.readString(rotated.toPath(), StandardCharsets.UTF_8));
        assertEquals("third-entry\n", Files.readString(current.toPath(), StandardCharsets.UTF_8));
        assertFalse(dir.listFiles() == null);
    }
}
