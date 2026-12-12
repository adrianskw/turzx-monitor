package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import dev.turzx.usage.AgentComplication.Decision;
import dev.turzx.usage.AgentComplication.Kind;
import dev.turzx.usage.common.R;

import org.json.JSONException;
import org.junit.Test;

public class AgentComplicationTest {
    private static final long FETCHED = 1_764_600_000_000L;
    private static final long MAX_AGE = 180_000L;
    private static final long WAITING_MAX_AGE = 1_500_000L;

    private static UsageSnapshot snapshotWithSessions(String sessionsJson, boolean agentsStale, long observedAt)
            throws JSONException {
        return UsageSnapshot.parse("""
                {"version":1,"usage":[],"agents":{"observed_at":%d,"stale":%s,"session_count":%s,"sessions":%s}}
                """.formatted(observedAt, agentsStale,
                sessionsJson.equals("[]") ? "0" : "2", sessionsJson));
    }

    private static WatchStore.Reading reading(UsageSnapshot snap, boolean stale, boolean waitingStale) {
        return new WatchStore.Reading(snap, WatchLink.CONNECTED, stale, waitingStale,
                FETCHED, MAX_AGE, WAITING_MAX_AGE);
    }

    @Test
    public void decideReturnsWaitingOneThenWaitingManyThenWorkingByModeAndStaleness() throws JSONException {
        UsageSnapshot oneWaiting = UsageSnapshot.parse("""
                {"version":1,"usage":[],"agents":{"observed_at":1764600000,"session_count":2,"sessions":[
                  {"tool":"codex","status":"possibly_waiting","topic":"Fix bug","since":1764599900},
                  {"tool":"claude","status":"working","topic":"Tests","since":1764599950}
                ]}}
                """);
        Decision single = AgentComplication.decide(reading(oneWaiting, false, false), true);
        assertEquals(new Decision(Kind.WAITING_ONE, R.string.codex, 1, "Fix bug", FETCHED + WAITING_MAX_AGE), single);

        // Once waiting expires, waitingOnly shows NONE, while AgentsComplication shows working count.
        Decision expiredWaitOnly = AgentComplication.decide(reading(oneWaiting, false, true), true);
        assertEquals(Kind.NONE, expiredWaitOnly.kind());
        Decision fallbackWorking = AgentComplication.decide(reading(oneWaiting, false, true), false);
        assertEquals(new Decision(Kind.WORKING, 0, 1, null, FETCHED + MAX_AGE), fallbackWorking);

        UsageSnapshot twoWaiting = snapshotWithSessions("""
                [
                  {"tool":"codex","status":"possibly_waiting","topic":"A","since":1764599900},
                  {"tool":"claude","status":"possibly_waiting","topic":"B","since":1764599910}
                ]""", false, 1_764_600_000L);
        Decision many = AgentComplication.decide(reading(twoWaiting, false, false), true);
        assertEquals(new Decision(Kind.WAITING_MANY, 0, 2, null, FETCHED + WAITING_MAX_AGE), many);
        assertNull(many.topic());
    }

    @Test
    public void decideHidesStaleOrUnobservedAgents() throws JSONException {
        UsageSnapshot active = snapshotWithSessions(
                """
                [{"tool":"codex","status":"working","topic":"Build","since":1764599900}]
                """, true, 1_764_600_000L);
        assertEquals(Kind.NONE, AgentComplication.decide(reading(active, false, false), false).kind());
        assertEquals(Kind.NONE, AgentComplication.decide(
                reading(snapshotWithSessions("[]", false, 0L), false, false), false).kind());
        assertEquals(Kind.NONE, AgentComplication.decide(reading(null, true, true), false).kind());

        WatchStore.Reading missingFetchedAt = new WatchStore.Reading(
                snapshotWithSessions("""
                        [{"tool":"codex","status":"working","topic":"Build","since":1764599900}]
                        """, false, 1_764_600_000L),
                WatchLink.CONNECTED, false, false, 0L, MAX_AGE, WAITING_MAX_AGE);
        assertEquals(Kind.NONE, AgentComplication.decide(missingFetchedAt, false).kind());
    }
}
