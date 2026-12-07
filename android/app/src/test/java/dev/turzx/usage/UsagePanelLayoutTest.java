package dev.turzx.usage;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;

import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.UsageSnapshot.Quota;
import dev.turzx.usage.common.R;

import org.junit.Test;

import java.util.List;

public class UsagePanelLayoutTest {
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
