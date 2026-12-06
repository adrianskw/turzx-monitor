package dev.turzx.usage;

/** How often the phone asks the desktop for a reading, shared by the app, widget, and watch. */
final class RefreshCadence {
    static final long MINUTE_MILLIS = 60_000L;
    static final long DEFAULT_MILLIS = MINUTE_MILLIS;
    /** JobScheduler's shortest period; anything faster needs the foreground service. */
    static final long SLOW_MILLIS = 15 * MINUTE_MILLIS;
    static final long ON_LOOK_FRESH_MILLIS = 2 * MINUTE_MILLIS;
    static final long WAIT_HOLD_SECONDS = 15 * 60L;
    static final long WAIT_READ_TIMEOUT_MILLIS = 17 * MINUTE_MILLIS;
    // Renew a persistent wait on each 15-minute hold before its 25-minute expiry.
    static final long WATCH_WAITING_RENEWAL_MILLIS = 14 * MINUTE_MILLIS;
    static final long WATCH_LIVENESS_MILLIS = 25 * MINUTE_MILLIS;
    static final long PUSH_PHONE_MAX_AGE_MILLIS = 25 * MINUTE_MILLIS;
    static final long PUSH_WATCH_MAX_AGE_MILLIS = 60 * MINUTE_MILLIS;
    static final long WAITING_EXPIRE_MILLIS = 25 * MINUTE_MILLIS;
    /** Slider stops, in minutes. The desktop itself polls the providers once a minute. */
    static final int[] STEPS_MINUTES = {1, 2, 5, 10, 15, 30, 60};
    static final long DEFAULT_STALE_MILLIS = staleAfter(DEFAULT_MILLIS);

    /** A reading is stale once a refresh is overdue by a margin: 3 min at 1 min, 25 min at 15 min. */
    /**
     * Whether a reading fetched at [fetchedAt] should be published again, the last one having
     * gone out with a reading from [lastAt]. A reading older than the last one means the clock
     * was set back: publish rather than wait out the gap.
     */
    static boolean republishDue(long fetchedAt, long lastAt, long every) {
        return fetchedAt < lastAt || fetchedAt - lastAt >= every;
    }

    static long staleAfter(long interval) {
        return interval + Math.max(2 * MINUTE_MILLIS, interval * 2 / 3);
    }

    /**
     * The least wait before the next poll after {@code failures} failed fetches in a row: polling
     * keeps its cadence through one failure, then slows to 2, 5 and 15 minutes while the desktop
     * stays unreachable. A network change, the screen turning on or a look at the watch still
     * tries at once, and the first success restores the cadence.
     */
    static long retryAfter(int failures) {
        return failures < 2 ? 0 : failures == 2 ? 2 * MINUTE_MILLIS : failures == 3 ? 5 * MINUTE_MILLIS : SLOW_MILLIS;
    }

    static boolean isStep(long interval) {
        for (int minutes : STEPS_MINUTES) {
            if (interval == minutes * MINUTE_MILLIS) {
                return true;
            }
        }
        return false;
    }

    private RefreshCadence() {}
}
