package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.json.JSONException;
import org.junit.Test;

public class WatchStoreTest {
    private static final long NOW = 1764600000L;
    private static final long FETCHED = NOW * 1000;

    private static UsageSnapshot snapshot(String status) throws JSONException {
        return UsageSnapshot.parse("""
                {"version":1,"usage":[],"agents":{"session_count":1,"sessions":[
                  {"tool":"codex","status":"%s","topic":"Release notes","since":1764599900}
                ]}}
                """.formatted(status));
    }

    private static WatchStore.Reading reading(UsageSnapshot snapshot, long fetchedAt, boolean waitingStale) {
        return new WatchStore.Reading(snapshot, WatchLink.CONNECTED, false, waitingStale, fetchedAt,
                RefreshCadence.DEFAULT_STALE_MILLIS, RefreshCadence.WAITING_EXPIRE_MILLIS);
    }

    @Test
    public void renewalRedrawsAWaitingAgentButLeavesUsageAndWorkingAgentsAlone() throws JSONException {
        UsageSnapshot waiting = snapshot("possibly_waiting");
        UsageSnapshot working = snapshot("working");
        assertEquals(new WatchStore.Change(false, true, false),
                WatchStore.changesBetween(reading(waiting, FETCHED, false),
                        reading(waiting, FETCHED + 1_000, false), false, NOW));
        assertEquals(new WatchStore.Change(false, false, false),
                WatchStore.changesBetween(reading(working, FETCHED, false),
                        reading(working, FETCHED + 1_000, false), false, NOW));
    }

    @Test
    public void waitingExpiryRedrawsAgentsAndAnAcknowledgedRefreshRedrawsBoth() throws JSONException {
        UsageSnapshot waiting = snapshot("possibly_waiting");
        WatchStore.Reading fresh = reading(waiting, FETCHED, false);
        WatchStore.Reading expired = reading(waiting, FETCHED, true);
        assertEquals(new WatchStore.Change(false, true, false),
                WatchStore.changesBetween(fresh, expired, false, NOW));
        assertEquals(new WatchStore.Change(true, true, true),
                WatchStore.changesBetween(fresh, fresh, true, NOW));
    }

    @Test
    public void connectionStateAndStaleChangesTriggerAllTilesAndWaitOnStatusTransitions() throws JSONException {
        UsageSnapshot working = snapshot("working");
        WatchStore.Reading connected = reading(working, FETCHED, false);
        WatchStore.Reading disconnected = new WatchStore.Reading(null, WatchLink.UNPAIRED, true, true, 0L,
                RefreshCadence.DEFAULT_STALE_MILLIS, RefreshCadence.WAITING_EXPIRE_MILLIS);
        assertEquals(new WatchStore.Change(true, true, true),
                WatchStore.changesBetween(connected, disconnected, false, NOW));
        assertEquals(new WatchStore.Change(false, false, false),
                WatchStore.changesBetween(connected, connected, false, NOW));

        WatchStore.Reading longerHorizon = new WatchStore.Reading(working, WatchLink.CONNECTED, false, false,
                FETCHED, RefreshCadence.DEFAULT_STALE_MILLIS + 60_000L, RefreshCadence.WAITING_EXPIRE_MILLIS);
        assertEquals(new WatchStore.Change(true, true, true),
                WatchStore.changesBetween(connected, longerHorizon, false, NOW));
    }

    @Test
    public void evaluateReadingPreservesRawFetchedAtAcrossSlightSkewAndRejectsLargeFutureSkew()
            throws JSONException {
        String body = """
                {"version":1,"usage":[],"agents":{"session_count":0,"sessions":[]}}
                """;
        long nowMs = FETCHED;
        WatchStore.Reading slightFuture = WatchStore.evaluateReading(
                WatchLink.CONNECTED, body, nowMs + 10_000L, 180_000L, 1_500_000L, false, nowMs);
        assertFalse(slightFuture.stale());
        assertEquals(nowMs + 10_000L, slightFuture.fetchedAt());
        assertFalse(WatchText.hasUnavailableTimestamp(slightFuture.fetchedAt(), nowMs));

        WatchStore.Reading farFuture = WatchStore.evaluateReading(
                WatchLink.CONNECTED, body, nowMs + 120_000L, 180_000L, 1_500_000L, false, nowMs);
        assertTrue(farFuture.stale());
        assertTrue(WatchText.hasUnavailableTimestamp(farFuture.fetchedAt(), nowMs));
    }
}
