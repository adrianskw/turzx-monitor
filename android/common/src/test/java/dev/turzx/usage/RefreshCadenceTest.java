package dev.turzx.usage;

import static dev.turzx.usage.RefreshCadence.MINUTE_MILLIS;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class RefreshCadenceTest {
    @Test
    public void staleAfterAnOverdueMargin() {
        assertEquals(3 * MINUTE_MILLIS, RefreshCadence.staleAfter(MINUTE_MILLIS));
        assertEquals(25 * MINUTE_MILLIS, RefreshCadence.staleAfter(15 * MINUTE_MILLIS));
        assertEquals(RefreshCadence.staleAfter(RefreshCadence.DEFAULT_MILLIS), RefreshCadence.DEFAULT_STALE_MILLIS);
    }

    @Test
    public void pollingBacksOffWhileTheDesktopIsUnreachable() {
        long[] expected = {0, 0, 2 * MINUTE_MILLIS, 5 * MINUTE_MILLIS, 15 * MINUTE_MILLIS, 15 * MINUTE_MILLIS};
        for (int failures = 0; failures < expected.length; failures++) {
            assertEquals("after " + failures, expected[failures], RefreshCadence.retryAfter(failures));
        }
        assertEquals(RefreshCadence.SLOW_MILLIS, RefreshCadence.retryAfter(1_000));
    }

    @Test
    public void onlySliderStopsAreSteps() {
        for (int minutes : RefreshCadence.STEPS_MINUTES) {
            assertTrue(RefreshCadence.isStep(minutes * MINUTE_MILLIS));
        }
        assertFalse(RefreshCadence.isStep(3 * MINUTE_MILLIS));
        assertFalse(RefreshCadence.isStep(0));
    }

    @Test
    public void theWatchIsRepublishedOnScheduleOrWhenTheClockGoesBack() {
        long every = RefreshCadence.WATCH_LIVENESS_MILLIS;
        long last = 100 * MINUTE_MILLIS;
        assertFalse(RefreshCadence.republishDue(last, last, every));
        assertFalse(RefreshCadence.republishDue(last + every - 1, last, every));
        assertTrue(RefreshCadence.republishDue(last + every, last, every));
        // a clock set back would otherwise hold the next push for the whole gap
        assertTrue(RefreshCadence.republishDue(last - 1, last, every));
        assertTrue("never published", RefreshCadence.republishDue(every, 0, every));
    }

    @Test
    public void pushHoldsRenewBeforeTheyExpire() {
        assertTrue(RefreshCadence.WAIT_READ_TIMEOUT_MILLIS > RefreshCadence.WAIT_HOLD_SECONDS * 1000);
        assertTrue(RefreshCadence.WATCH_WAITING_RENEWAL_MILLIS < RefreshCadence.WAITING_EXPIRE_MILLIS);
        assertEquals(RefreshCadence.SLOW_MILLIS, RefreshCadence.retryAfter(Integer.MAX_VALUE));
        assertTrue(RefreshCadence.republishDue(100_000L, -1L, 60_000L));
    }
}
