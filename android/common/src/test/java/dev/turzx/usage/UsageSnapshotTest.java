package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import dev.turzx.usage.UsageSnapshot.Agent;
import dev.turzx.usage.UsageSnapshot.AgentState;
import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.common.R;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;

/**
 * The desktop feed as {@code src/companion.rs} and the widgets' {@code phone_usage} /
 * {@code phone_agents} write it: times are floats, and missing values are JSON nulls.
 */
public class UsageSnapshotTest {
    private static final String FEED = """
            {"version": 1, "epoch": "3f2a9c0d11e4b7a8", "rev": 7, "sample": 42,
             "usage": [
               {"id": "codex", "observed_at": 1764600000.5, "stale": false,
                "short": {"used_percent": 26, "reset_at": 1764604620.0, "unstarted": false, "pace_percent": 75.0},
                "weekly": {"used_percent": 54, "reset_at": 1764816000.0, "unstarted": false, "pace_percent": null},
                "argon": null,
                "saved_resets": {"available": 3, "next_expiry_at": 1765636800.0}},
               {"id": "agy", "observed_at": null, "stale": true,
                "short": {"used_percent": 0, "reset_at": null, "unstarted": true, "pace_percent": null},
                "weekly": null, "argon": null, "saved_resets": null},
               {"id": "claude", "observed_at": 1764600010.0, "stale": false,
                "short": {"used_percent": 143, "reset_at": 1764609720.0, "unstarted": false, "pace_percent": 46.0},
                "weekly": {"used_percent": 31, "reset_at": 1764967200.0, "unstarted": false, "pace_percent": 41.0},
                "argon": null,
                "saved_resets": {"available": 1, "next_expiry_at": 1764664800.0}}
             ],
             "agents": {"observed_at": 1764600011.25, "stale": false, "session_count": 4,
               "working": 2, "possibly_waiting": 1, "waiting_key": "00c0ffee00c0ffee", "idle": 1,
               "sessions": [
                 {"tool": "claude", "topic": "turzx", "status": "possibly_waiting", "since": 1764599000.9,
                  "model": "opus-5-5", "effort": "high", "orchestrator": false,
                  "context_tokens": 84000, "context_percent": 42},
                 {"tool": "codex", "topic": null, "status": "working", "since": 1764599900.0,
                  "model": "gpt-6.2-astra", "effort": "xhigh", "orchestrator": false,
                  "context_tokens": null, "context_percent": null},
                 {"tool": "agy", "topic": "Release notes", "status": "working", "since": 1764598000.0,
                  "model": "gemini-4-neon", "effort": null, "orchestrator": true,
                  "context_tokens": 52000, "context_percent": 26},
                 {"tool": "kiro", "topic": "x", "status": "sleeping", "since": 1764590000.0,
                  "model": null, "effort": null, "orchestrator": false,
                  "context_tokens": null, "context_percent": null}
               ]}}
            """;

    @Test
    public void readsProvidersInFixedOrderWhateverTheFeedOrder() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        assertEquals("3f2a9c0d11e4b7a8", s.epoch);
        assertEquals(7, s.rev);
        assertEquals(42, s.sample);
        assertEquals(3, s.providers.size());
        assertEquals(R.string.claude, s.providers.get(0).name());
        assertEquals(R.string.codex, s.providers.get(1).name());
        assertEquals(R.string.antigravity, s.providers.get(2).name());
    }

    @Test
    public void readsQuotasAndSavedResets() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        Provider claude = s.providers.get(0);
        assertFalse(claude.stale());
        assertEquals("a spent quota clamps to 100", 100, claude.shortWindow().usedPercent());
        assertEquals("and shows 99", 99, claude.shortWindow().shownPercent());
        assertEquals(1764609720L, claude.shortWindow().resetAt());
        assertEquals(-1, claude.shortWindow().fixedMinutes());
        assertEquals(46, claude.shortWindow().pacePercent());
        assertNull(claude.argon());
        assertEquals(1, claude.savedResets());
        assertEquals(1764664800L, claude.nextExpiryAt());

        Provider codex = s.providers.get(1);
        assertEquals("no pace", -1, codex.weeklyWindow().pacePercent());
        assertEquals(3, codex.savedResets());

        Provider agy = s.providers.get(2);
        assertTrue(agy.stale());
        assertEquals("an unstarted window shows its full length", 5 * 60, agy.shortWindow().fixedMinutes());
        assertEquals(5 * 60, agy.shortWindow().minutesUntilReset(1764600000L));
        assertNull(agy.weeklyWindow());
        assertEquals(0, agy.savedResets());
        assertEquals(0, agy.nextExpiryAt());
    }

    @Test
    public void theSame99PercentLabelTurnsRedAndTriggersAnUpdateAtExhaustion() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        JSONObject shortWindow = root.getJSONArray("usage").getJSONObject(0).getJSONObject("short");
        shortWindow.put("used_percent", 99);
        UsageSnapshot almost = UsageSnapshot.parse(root.toString());
        shortWindow.put("used_percent", 100);
        UsageSnapshot exhausted = UsageSnapshot.parse(root.toString());

        var before = almost.providers.get(1).shortWindow();
        var after = exhausted.providers.get(1).shortWindow();
        assertEquals(99, before.shownPercent());
        assertEquals(99, after.shownPercent());
        assertEquals(R.color.text_primary, before.percentTextColor());
        assertEquals(R.color.quota_exhausted, after.percentTextColor());
        assertTrue(UsageSnapshot.usageDiffers(almost, exhausted, 1764600000L));
    }

    @Test
    public void aStartedWindowReadsJustUnderItsLength() throws JSONException {
        long now = 1764600000L;
        JSONObject root = new JSONObject(FEED);
        JSONObject codex = root.getJSONArray("usage").getJSONObject(0);
        codex.getJSONObject("short").put("reset_at", now + 5 * 3600);
        codex.getJSONObject("weekly").put("reset_at", now + 7 * 86400);
        Provider p = UsageSnapshot.parse(root.toString()).providers.get(1);
        assertEquals("4h59m", 4 * 60 + 59, p.shortWindow().minutesUntilReset(now + 1));
        assertEquals("6d23h", (7 * 24 - 1) * 60, p.weeklyWindow().minutesUntilReset(now + 1) / 60 * 60);
        assertEquals("the last minute", 0, p.shortWindow().minutesUntilReset(now + 5 * 3600 - 59));
    }

    @Test
    public void readsAgentsWithModelLabelsAndNulls() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        assertEquals(4, s.agents.size());
        assertEquals(4, s.agentCount);
        assertEquals(1764600011L, s.agentObservedAt);

        Agent claude = s.agents.get(0);
        assertEquals(AgentState.WAITING, claude.state());
        assertEquals(1764599000L, claude.since());
        assertEquals("Opus 5.5", claude.model());
        assertEquals("high", claude.effort());
        assertEquals(42, claude.contextPercent());

        Agent codex = s.agents.get(1);
        assertEquals("", codex.topic());
        assertEquals("6.2 Astra", codex.model());
        assertEquals(0, codex.contextTokens());
        assertEquals(-1, codex.contextPercent());

        Agent agy = s.agents.get(2);
        assertEquals("4 Neon", agy.model());
        assertEquals("orchestrator runs record no effort", "", agy.effort());
        assertTrue(agy.orchestrator());

        Agent unknown = s.agents.get(3);
        assertEquals(R.string.unknown_agent, unknown.toolLabel());
        assertEquals(AgentState.UNKNOWN, unknown.state());
        assertEquals("", unknown.model());
    }

    @Test
    public void countsComeFromTheFeedAndWaitingNeedsLiveAgents() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        assertEquals(2, s.agentCounts.working());
        assertEquals(1, s.agentCounts.waiting());
        assertEquals(1, s.agentCounts.idle());
        assertTrue(s.hasWaiting());
        assertTrue(s.waitingSignature().startsWith("live:1:00c0ffee00c0ffee:"));

        JSONObject root = new JSONObject(FEED);
        root.getJSONObject("agents").put("stale", true);
        UsageSnapshot stale = UsageSnapshot.parse(root.toString());
        assertFalse(stale.hasWaiting());
        assertEquals("stale", stale.waitingSignature());
    }

    @Test
    public void nullWaitingKeyUsesTheAgentSummary() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        JSONObject agents = root.getJSONObject("agents");
        agents.put("waiting_key", JSONObject.NULL);
        UsageSnapshot s = UsageSnapshot.parse(root.toString());
        assertTrue(s.hasWaiting());
        assertTrue(s.waitingSignature().startsWith("live:1::"));
        assertTrue(s.waitingSignature().contains("|turzx|Opus 5.5"));
    }

    @Test
    public void aFeedWithoutAgentsStillReadsUsage() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        root.put("agents", JSONObject.NULL);
        root.remove("rev");
        UsageSnapshot s = UsageSnapshot.parse(root.toString());
        assertEquals(3, s.providers.size());
        assertTrue(s.agents.isEmpty());
        assertEquals(-1, s.rev);
        assertFalse(s.hasWaiting());
    }

    @Test
    public void rejectsAnotherFormatVersion() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        root.put("version", 2);
        assertThrows(JSONException.class, () -> UsageSnapshot.parse(root.toString()));
    }

    @Test
    public void smallClockDriftIsNotAChange() throws JSONException {
        long now = 1764600000L;
        UsageSnapshot before = UsageSnapshot.parse(FEED);
        assertFalse(UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(FEED), now));

        JSONObject root = new JSONObject(FEED);
        JSONObject codexShort = root.getJSONArray("usage").getJSONObject(0).getJSONObject("short");
        codexShort.put("reset_at", 1764604620.0 + 120);
        assertFalse("a reset two minutes later", UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));
        codexShort.put("used_percent", 27);
        assertTrue("a percent", UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));
    }

    @Test
    public void watchUsageRepublishesAfterACreditIsSpentOrItsExpiryBecomesUnknown() throws JSONException {
        long now = 1764600000L;
        UsageSnapshot before = UsageSnapshot.parse(FEED);
        JSONObject root = new JSONObject(FEED);
        JSONObject resets = root.getJSONArray("usage").getJSONObject(0).getJSONObject("saved_resets");

        long expiry = resets.getLong("next_expiry_at");
        resets.put("next_expiry_at", expiry + 1800);
        assertFalse(UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));
        resets.put("next_expiry_at", expiry + 1801);
        assertTrue(UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));
        resets.put("next_expiry_at", JSONObject.NULL);
        assertTrue(UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));

        resets.put("next_expiry_at", expiry);
        resets.put("available", 2);
        assertTrue(UsageSnapshot.usageDiffers(before, UsageSnapshot.parse(root.toString()), now));
    }

    @Test
    public void anUnstartedWindowTriggersAWatchUpdateEvenWhenUsageStaysAtZero() throws JSONException {
        long now = 1764600000L;
        JSONObject root = new JSONObject(FEED);
        JSONObject window = root.getJSONArray("usage").getJSONObject(2).getJSONObject("short");
        window.put("used_percent", 0);
        UsageSnapshot before = UsageSnapshot.parse(root.toString());
        // Hold the reset timestamp fixed to isolate the rendered state change.
        window.put("unstarted", true);
        UsageSnapshot after = UsageSnapshot.parse(root.toString());
        assertTrue(UsageSnapshot.usageDiffers(before, after, now));
    }

    @Test
    public void aMissingReadingDiffersFromARealOneButNotFromAnotherMissingOne() throws JSONException {
        // The phone compares against the last push and against one still in flight; either may
        // have gone out with no reading (signed out, desktop down).
        long now = 1764600000L;
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        assertTrue(UsageSnapshot.usageDiffers(null, s, now));
        assertTrue(UsageSnapshot.usageDiffers(s, null, now));
        assertFalse(UsageSnapshot.usageDiffers(null, null, now));
        assertTrue(UsageSnapshot.agentsDiffer(null, s));
        assertTrue(UsageSnapshot.agentsDiffer(s, null));
        assertFalse(UsageSnapshot.agentsDiffer(null, null));
        assertFalse(UsageSnapshot.agentsDiffer(s, UsageSnapshot.parse(FEED)));
    }

    @Test
    public void watchSignatureIgnoresOrderButNotTheFork() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        JSONObject root = new JSONObject(FEED);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        var first = sessions.getJSONObject(0);
        sessions.put(0, sessions.getJSONObject(1));
        sessions.put(1, first);
        assertEquals(s.watchAgentsSignature(), UsageSnapshot.parse(root.toString()).watchAgentsSignature());

        sessions.getJSONObject(2).put("orchestrator", false);
        assertNotEquals(s.watchAgentsSignature(), UsageSnapshot.parse(root.toString()).watchAgentsSignature());
    }

    @Test
    public void currentDesktopSamplesTakePriorityOverRevisionAndArrivalOrder() throws JSONException {
        UsageSnapshot s = UsageSnapshot.parse(FEED);
        assertTrue(s.isOlderThan(s.epoch, 43, 6, false, false));
        assertTrue(s.isOlderThan(s.epoch, 42, 7, false, false));
        assertFalse(s.isOlderThan(s.epoch, 41, 8, true, true));
        assertFalse("desktop restarted", s.isOlderThan("other-epoch", 99, 99, false, false));
        assertTrue("late reply from before restart", s.isOlderThan("other-epoch", 1, 1, true, false));
    }

    @Test
    public void feedsWithoutSamplesFallBackToRevisionThenResponseOrder() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        root.remove("sample");
        UsageSnapshot legacy = UsageSnapshot.parse(root.toString());
        assertTrue(legacy.isOlderThan(legacy.epoch, 42, 8, false, false));
        assertTrue(legacy.isOlderThan(legacy.epoch, 42, 7, false, true));
        assertFalse(legacy.isOlderThan(legacy.epoch, 42, 7, true, false));
        assertFalse(legacy.isOlderThan(legacy.epoch, 42, 6, true, true));
        assertTrue("legacy cached reply", UsageSnapshot.parse(FEED)
                .isOlderThan(legacy.epoch, -1, 7, false, true));
    }

    @Test
    public void nullEpochAndUppercaseClaudeModelAreNormalized() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        root.put("epoch", JSONObject.NULL);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        sessions.getJSONObject(0).put("model", "OPUS-5-5");
        UsageSnapshot s = UsageSnapshot.parse(root.toString());
        assertEquals("", s.epoch);
        assertEquals("Opus 5.5", s.agents.get(0).model());
    }

    @Test
    public void modelLabelsStripOneMillionSuffixTwoPartClaudeAndVendorPrefixes() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        sessions.getJSONObject(0).put("model", "claude-opus-4-5[1m]");
        sessions.getJSONObject(1).put("model", "gpt-6.2-astra[1m]");
        sessions.getJSONObject(2).put("model", "claude-sonnet-4");
        sessions.getJSONObject(3).put("model", "custom-model[1M]");
        UsageSnapshot s = UsageSnapshot.parse(root.toString());
        assertEquals("Opus 4.5", s.agents.get(0).model());
        assertEquals("6.2 Astra", s.agents.get(1).model());
        assertEquals("Sonnet 4", s.agents.get(2).model());
        assertEquals("custom-model", s.agents.get(3).model());

        sessions.getJSONObject(0).put("model", "claude-opus-4-20250514");
        assertEquals("Opus 4", UsageSnapshot.parse(root.toString()).agents.get(0).model());
    }

    @Test
    public void usageDiffersDetectsPacePercentChange() throws JSONException {
        long now = 1_764_600_000L;
        UsageSnapshot base = UsageSnapshot.parse(FEED);
        JSONObject paceShift = new JSONObject(FEED);
        paceShift.getJSONArray("usage").getJSONObject(0).getJSONObject("short").put("pace_percent", 82.0);
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(paceShift.toString()), now));
    }

    @Test
    public void usageDiffersDetectsStaleResetsExpiryAndResetThreshold() throws JSONException {
        long now = 1_764_600_000L;
        UsageSnapshot base = UsageSnapshot.parse(FEED);

        JSONObject staleProviderRoot = new JSONObject(FEED);
        staleProviderRoot.getJSONArray("usage").getJSONObject(0).put("stale", true);
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(staleProviderRoot.toString()), now));

        JSONObject creditRoot = new JSONObject(FEED);
        creditRoot.getJSONArray("usage").getJSONObject(0).getJSONObject("saved_resets").put("available", 2);
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(creditRoot.toString()), now));

        JSONObject expiryShift = new JSONObject(FEED);
        expiryShift.getJSONArray("usage").getJSONObject(0).getJSONObject("saved_resets")
                .put("next_expiry_at", 1765636800.0 + 1801.0);
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(expiryShift.toString()), now));

        JSONObject jitterShift = new JSONObject(FEED);
        jitterShift.getJSONArray("usage").getJSONObject(0).getJSONObject("short")
                .put("reset_at", 1764604620.0 + 120.0);
        assertFalse(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(jitterShift.toString()), now));

        JSONObject largeShift = new JSONObject(FEED);
        largeShift.getJSONArray("usage").getJSONObject(0).getJSONObject("short")
                .put("reset_at", 1764604620.0 + 181.0);
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(largeShift.toString()), now));

        // Crossing reset_at into resetDue flips usageDiffers even when JSON matches.
        assertTrue(UsageSnapshot.usageDiffers(base, UsageSnapshot.parse(FEED), 1_764_605_000L) == false);
        JSONObject resetRoot = new JSONObject(FEED);
        resetRoot.getJSONArray("usage").getJSONObject(0).getJSONObject("short").put("reset_at", now + 10);
        UsageSnapshot preReset = UsageSnapshot.parse(resetRoot.toString());
        resetRoot.getJSONArray("usage").getJSONObject(0).getJSONObject("short").put("reset_at", now - 1);
        UsageSnapshot postReset = UsageSnapshot.parse(resetRoot.toString());
        assertTrue(UsageSnapshot.usageDiffers(preReset, postReset, now));
    }

    @Test
    public void claudeRemoteIdParsingAndPhoneUrlGeneration() throws JSONException {
        JSONObject root = new JSONObject(FEED);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        sessions.getJSONObject(0).put("remote_id", "session_01AbC_9-0");

        UsageSnapshot bridged = UsageSnapshot.parse(root.toString());
        assertEquals("session_01AbC_9-0", bridged.agents.get(0).remoteId());
        assertEquals("https://claude.ai/code/session_01AbC_9-0", bridged.agents.get(0).phoneUrl());

        // Null, missing, or unsafe remote_id values fall back to the Claude Code tab URL.
        String[] unsafe = {null, "", "bad id", "../etc", "session_01?q=1", "session/sub", "a".repeat(129)};
        for (String bad : unsafe) {
            sessions.getJSONObject(0).put("remote_id", bad == null ? JSONObject.NULL : bad);
            UsageSnapshot local = UsageSnapshot.parse(root.toString());
            assertEquals("", local.agents.get(0).remoteId());
            assertEquals("https://claude.ai/code", local.agents.get(0).phoneUrl());
        }

        sessions.getJSONObject(0).remove("remote_id");
        UsageSnapshot unbridged = UsageSnapshot.parse(root.toString());
        assertEquals("", unbridged.agents.get(0).remoteId());
        assertEquals("https://claude.ai/code", unbridged.agents.get(0).phoneUrl());
        assertTrue(UsageSnapshot.agentsDiffer(unbridged, bridged));
        assertTrue(UsageSnapshot.agentsDiffer(bridged, unbridged));

        assertEquals("https://claude.ai/code/session_01Direct",
                Agent.phoneUrlFor(R.string.claude, "session_01Direct"));
    }

    @Test
    public void missingOrUnrecognizedIdsKeepTheProviderDashboard() throws JSONException {
        var local = UsageSnapshot.parse(FEED);
        var root = new JSONObject(FEED);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        sessions.getJSONObject(1).put("remote_id", "task_OtherSource");
        sessions.getJSONObject(2).put("remote_id", "session_01OtherSource");
        var withIds = UsageSnapshot.parse(root.toString());
        for (var snapshot : new UsageSnapshot[] {local, withIds}) {
            assertEquals("https://chatgpt.com/codex", snapshot.agents.get(1).phoneUrl());
            assertEquals("https://antigravity.google.com/", snapshot.agents.get(2).phoneUrl());
            assertEquals("", snapshot.agents.get(1).remoteId());
            assertEquals("", snapshot.agents.get(2).remoteId());
            assertNull(snapshot.agents.get(3).phoneUrl());
        }
    }

    @Test
    public void codexThreadLinksDistinguishRowsWithTheSameTopic() throws JSONException {
        var root = new JSONObject(FEED);
        var sessions = root.getJSONObject("agents").getJSONArray("sessions");
        var row = sessions.getJSONObject(1);
        var sameTopic = new JSONObject(row.toString());
        String firstId = "01900000-1234-7890-abcd-000000000001";
        String secondId = "01900000-1234-7890-abcd-000000000002";
        row.put("remote_id", firstId);
        sameTopic.put("remote_id", secondId);
        sessions.put(sameTopic);

        var snapshot = UsageSnapshot.parse(root.toString());
        assertEquals(snapshot.agents.get(1).topic(), snapshot.agents.get(4).topic());
        assertEquals("codex://threads/" + firstId, snapshot.agents.get(1).phoneUrl());
        assertEquals("codex://threads/" + secondId, snapshot.agents.get(4).phoneUrl());
        row.put("remote_id", firstId + "?redirect=wrong");
        var invalid = UsageSnapshot.parse(root.toString());
        assertEquals("https://chatgpt.com/codex", invalid.agents.get(1).phoneUrl());
        assertTrue(UsageSnapshot.agentsDiffer(snapshot, invalid));
    }
}
