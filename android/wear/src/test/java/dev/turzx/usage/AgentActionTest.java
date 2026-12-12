package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import dev.turzx.usage.UsageSnapshot.AgentState;
import dev.turzx.usage.common.R;

import org.junit.Test;

public class AgentActionTest {
    private static final long NOW = 1_764_600_000L;

    @Test
    public void bridgedClaudeSpecTargetsExactRemoteSession() {
        AgentActionActivity.Spec spec = AgentActionActivity.resolveSpec(
                R.string.claude, "turzx-5in-display", "WORKING", NOW - 120, NOW, false,
                "Opus 5.5", "high", false, 42, "session_01AbC_9", NOW);
        assertNotNull(spec);
        assertTrue(spec.hasSessionLink());
        assertEquals("session_01AbC_9", spec.remoteId());
        assertEquals("https://claude.ai/code/session_01AbC_9", spec.phoneUrl());
        assertEquals(AgentState.WORKING, spec.state());
        assertEquals(42, spec.contextPercent());
    }

    @Test
    public void unbridgedOrUnsafeRemoteIdFallsBackToClaudeCodeTab() {
        String[] badIds = {null, "", "../escape", "session_01?q=1", "https://evil.example/x", "a".repeat(129)};
        for (String id : badIds) {
            AgentActionActivity.Spec spec = AgentActionActivity.resolveSpec(
                    R.string.claude, "local-task", "IDLE", NOW - 60, NOW, false,
                    "Opus 5.5", "high", false, -1, id, NOW);
            assertNotNull(spec);
            assertFalse(spec.hasSessionLink());
            assertEquals("", spec.remoteId());
            assertEquals("https://claude.ai/code", spec.phoneUrl());
        }
    }

    @Test
    public void codexAndAntigravityCardsOpenDashboards() {
        var codex = AgentActionActivity.resolveSpec(
                R.string.codex, "build", "WORKING", NOW - 30, NOW, false,
                "6.2 Astra", "xhigh", false, 20, "", NOW);
        assertEquals("https://chatgpt.com/codex", codex.phoneUrl());
        assertEquals(dev.turzx.usage.wear.R.string.watch_open_codex_web, codex.destinationLabel());
        assertFalse(codex.hasSessionLink());

        var agy = AgentActionActivity.resolveSpec(
                R.string.antigravity, "notes", "IDLE", NOW - 30, NOW, false,
                "4 Neon", "", true, 20, "session_01Ignored", NOW);
        assertEquals("https://antigravity.google.com/", agy.phoneUrl());
        assertEquals(dev.turzx.usage.wear.R.string.watch_open_antigravity_web, agy.destinationLabel());
        assertFalse(agy.hasSessionLink());
        assertTrue(agy.orchestrator());
    }

    @Test
    public void codexCardUsesSelectedThreadFromTileExtras() {
        String thread = "01900000-1234-7890-abcd-000000000001";
        var card = AgentActionActivity.resolveSpec(
                R.string.codex, "build", "WORKING", NOW - 30, NOW, false,
                "6.2 Sol", "high", false, 20, thread, NOW);
        assertEquals("codex://threads/" + thread, card.phoneUrl());
        assertEquals(dev.turzx.usage.wear.R.string.watch_open_codex_thread, card.destinationLabel());
        assertTrue(card.hasSessionLink());
    }

    @Test
    public void unsupportedToolsCannotLaunchOnPhone() {
        assertNull(AgentActionActivity.resolveSpec(
                R.string.unknown_agent, "notes", "IDLE", NOW - 30, NOW, false,
                "", "", false, -1, "session_01Ignored", NOW));
    }

    @Test
    public void tileNamesTheToolSoAnAppUpdateCannotBreakTheTap() {
        for (int label : new int[] {R.string.claude, R.string.codex, R.string.antigravity}) {
            assertEquals(label, AgentActionActivity.toolLabel(AgentActionActivity.toolName(label)));
        }
        assertEquals("claude", AgentActionActivity.toolName(R.string.claude));
        // A tile built by the version that passed a resource id reads as no name.
        assertEquals(0, AgentActionActivity.toolLabel(null));
        assertEquals(0, AgentActionActivity.toolLabel("gemini"));
    }

    @Test
    public void missingToolDoesNotOpenAnUnrelatedConversation() {
        assertNull(AgentActionActivity.resolveSpec(
                0, null, null, 0L, 0L, false, null, null, false, -1, null, NOW));
    }

}
