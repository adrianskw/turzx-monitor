package dev.turzx.usage;

/** How often the phone asks the desktop for a reading, shared by the app, widget, and watch. */
final class RefreshCadence {
    static final long MINUTE_MILLIS = 60_000L;
    static final long DEFAULT_MILLIS = MINUTE_MILLIS;
    /** JobScheduler's shortest period; anything faster needs the foreground service. */
    static final long SLOW_MILLIS = 15 * MINUTE_MILLIS;
    /** Slider stops, in minutes. The desktop itself polls the providers once a minute. */
    static final int[] STEPS_MINUTES = {1, 2, 5, 10, 15, 30, 60};
    static final long DEFAULT_STALE_MILLIS = staleAfter(DEFAULT_MILLIS);

    /** A reading is stale once a refresh is overdue by a margin: 3 min at 1 min, 25 min at 15 min. */
    static long staleAfter(long interval) {
        return interval + Math.max(2 * MINUTE_MILLIS, interval * 2 / 3);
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
