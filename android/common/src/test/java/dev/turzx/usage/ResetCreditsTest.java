package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.common.R;

import org.junit.Test;

public class ResetCreditsTest {
    @Test
    public void savedResetsShowWhileTheyLast() {
        long now = 1_764_600_000L;
        assertTrue(ResetCredits.shown(credits(2, now + 3_600), now));
        assertTrue("expiry unknown", ResetCredits.shown(credits(1, 0), now));
        assertFalse("expired", ResetCredits.shown(credits(1, now - 1), now));
        assertFalse("none saved", ResetCredits.shown(credits(0, now + 3_600), now));
        assertEquals("9", ResetCredits.count(credits(12, 0)));
        assertTrue(ResetCredits.soon(credits(1, now + 86_400), now));
        assertFalse(ResetCredits.soon(credits(1, now + 86_401), now));
        assertFalse(ResetCredits.soon(credits(1, 0), now));
        assertFalse(ResetCredits.soon(credits(1, now), now));
        assertEquals("1", ResetCredits.count(credits(1, 0)));
    }

    private static Provider credits(int saved, long nextExpiryAt) {
        return new Provider(R.string.claude, R.color.claude, null, null, null, saved, nextExpiryAt, false);
    }
}
