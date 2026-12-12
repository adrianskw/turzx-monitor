package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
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

    @Test
    public void theLastHourCountsDownInMinutes() {
        long now = 1_764_600_000L;
        assertLeft(59, R.string.credit_minutes_short, R.plurals.credit_minutes, now + 59 * 60, now);
        assertLeft(30, R.string.credit_minutes_short, R.plurals.credit_minutes, now + 29 * 60 + 1, now);
        assertLeft(1, R.string.credit_minutes_short, R.plurals.credit_minutes, now + 1, now);
        // Past 59 minutes, rounding up gives 1h rather than "60m".
        assertLeft(1, R.string.credit_hours_short, R.plurals.credit_hours, now + 59 * 60 + 1, now);
        assertLeft(23, R.string.credit_hours_short, R.plurals.credit_hours, now + 23 * 3_600, now);
        assertLeft(1, R.string.credit_days_short, R.plurals.credit_days, now + 86_400, now);
        assertLeft(10, R.string.credit_days_short, R.plurals.credit_days, now + 10 * 86_400 - 60, now);
        assertNull("expired", ResetCredits.left(credits(1, now), now));
        assertNull("expiry unknown", ResetCredits.left(credits(1, 0), now));
    }

    private static void assertLeft(int count, int shortForm, int spoken, long expiresAt, long now) {
        assertEquals(new ResetCredits.Left(count, shortForm, spoken), ResetCredits.left(credits(1, expiresAt), now));
    }

    private static Provider credits(int saved, long nextExpiryAt) {
        return new Provider(R.string.claude, R.color.claude, null, null, null, saved, nextExpiryAt, false);
    }
}
