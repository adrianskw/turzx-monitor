package dev.turzx.usage;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import dev.turzx.usage.UsageSnapshot.Agent;
import dev.turzx.usage.UsageSnapshot.AgentState;
import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.UsageSnapshot.Quota;
import dev.turzx.usage.common.R;

import org.junit.Test;

import java.util.List;

public class UsagePanelLayoutTest {
    @Test
    public void pairedSameTitleRowsOpenTheirOwnConversations() {
        String first = "01900000-1234-7890-abcd-000000000001";
        String second = "01900000-1234-7890-abcd-000000000002";
        assertEquals("codex://threads/" + first,
                UsagePanel.agentOpenUrl(agent(R.string.codex, first), true, true));
        assertEquals("codex://threads/" + second,
                UsagePanel.agentOpenUrl(agent(R.string.codex, second), true, true));
        assertEquals("https://claude.ai/code/session_01Example",
                UsagePanel.agentOpenUrl(agent(R.string.claude, "session_01Example"), true, false));
    }

    @Test
    public void phoneRowLinksUseAvailableDestinationsAndKeepSamplesInert() {
        Agent codex = agent(R.string.codex, "01900000-1234-7890-abcd-000000000001");
        assertNull(UsagePanel.agentOpenUrl(codex, false, true));
        assertNull(UsagePanel.agentOpenUrl(agent(R.string.unknown_agent, ""), true, true));
        assertEquals("https://chatgpt.com/codex", UsagePanel.agentOpenUrl(codex, true, false));
        assertEquals("https://chatgpt.com/codex",
                UsagePanel.agentOpenUrl(agent(R.string.codex, ""), true, true));
        assertEquals("https://antigravity.google.com/",
                UsagePanel.agentOpenUrl(agent(R.string.antigravity, ""), true, false));
    }

    private static Agent agent(int tool, String id) {
        return new Agent(tool, AgentState.WORKING, 1, 0, -1, "Shared title", "", "", false, id);
    }

    @Test
    public void providerRowsCountsArgonAsAnExtraRow() {
        Quota q = new Quota(R.string.short_window, 10, -1, 0L, -1);
        Provider standard = new Provider(R.string.codex, R.color.codex, q, q, null, 0, 0L, false);
        Provider withArgon = new Provider(R.string.antigravity, R.color.gemini, q, null, q, 0, 0L, false);
        assertEquals(3, UsagePanel.providerRows(List.of(standard, withArgon)));
        assertEquals(0, UsagePanel.providerRows(List.of()));
    }

    @Test
    public void computeAgentSpaceAndRowCountsScaleAndGuardZeroDivisors() {
        assertEquals(Integer.MAX_VALUE, UsagePanel.computeAgentSpace(0, 1.0f, 3, 50, 90));
        // 420 / 1.5 - (90 + 3 * 50) = 280 - 240 = 40
        assertEquals(40, UsagePanel.computeAgentSpace(420, 1.5f, 3, 50, 90));

        // 130dp fits 3 compact rows (3 * 36 = 108dp) + 22dp spare -> 1 full row (diff 16dp), total 3 shown.
        assertArrayEquals(new int[] {3, 1}, UsagePanel.computeAgentRowCounts(6, 5, 130, 36, 52, true));
        // Full-screen activity list uses Integer.MAX_VALUE height and shows all sessions without widget cap.
        assertArrayEquals(new int[] {6, 6}, UsagePanel.computeAgentRowCounts(6, 5, Integer.MAX_VALUE, 36, 52, false));
        // Degenerate dimensions must never divide by zero.
        assertArrayEquals(new int[] {4, 4}, UsagePanel.computeAgentRowCounts(6, 4, 200, 0, 0, true));
        assertArrayEquals(new int[] {2, 2}, UsagePanel.computeAgentRowCounts(6, 4, 80, 40, 40, true));
    }
}
