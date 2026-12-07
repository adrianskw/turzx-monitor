package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;

import org.junit.Test;

public class WatchLinkTest {
    @Test
    public void dataLayerPathsAndRefreshFlagsMatchProtocol() {
        assertEquals("/turzx/watch/v1/snapshot", WatchLink.SNAPSHOT_PATH);
        assertEquals("/turzx/watch/v1/refresh", WatchLink.REFRESH_PATH);
        assertEquals((byte) 1, WatchLink.REFRESH_TAP);
        assertEquals((byte) 2, WatchLink.REFRESH_VIEW);
        assertNotEquals(WatchLink.REFRESH_TAP, WatchLink.REFRESH_VIEW);
    }

    @Test
    public void linkStatesAndKeysAreDistinct() {
        assertEquals("connected", WatchLink.CONNECTED);
        assertEquals("unpaired", WatchLink.UNPAIRED);
        assertEquals("paused", WatchLink.PAUSED);
        assertEquals("body", WatchLink.BODY);
        assertEquals("fetched_at", WatchLink.FETCHED_AT);
        assertEquals("max_age", WatchLink.MAX_AGE);
        assertEquals("waiting_max_age", WatchLink.WAITING_MAX_AGE);
        assertEquals("rev", WatchLink.REVISION);
        assertEquals("ack", WatchLink.ACK);
    }
}
