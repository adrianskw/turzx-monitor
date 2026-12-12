package dev.turzx.usage;

import android.content.Context;

import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.common.R;

/**
 * Saved resets as the phone, its widget and the watch show them: a count on the provider's logo
 * and the next expiry under it, in whole days, then hours in the last day, then minutes in the last
 * hour, each rounded up. "59m" is as wide as "10d" or "18h" in the monospace font they're set in.
 */
final class ResetCredits {
    private static final long MINUTE = 60;
    private static final long HOUR = 3_600;
    private static final long DAY = 86_400;

    /** Time left as a count of one unit, with that unit's short and spoken forms. */
    record Left(int count, int shortForm, int spoken) {}

    private ResetCredits() {}

    /** Whether the provider has saved resets left (Claude and Codex; Antigravity has none). */
    static boolean shown(Provider provider, long now) {
        return provider.savedResets() > 0 && (provider.nextExpiryAt() == 0 || provider.nextExpiryAt() > now);
    }

    /** The count on the logo; more than nine reads 9. */
    static String count(Provider provider) {
        return String.valueOf(Math.min(9, provider.savedResets()));
    }

    /** "10d", "18h" or "59m" until the next saved reset expires, or null when no expiry is known. */
    static String expiry(Context context, Provider provider, long now) {
        Left left = left(provider, now);
        return left == null ? null : context.getString(left.shortForm(), left.count());
    }

    /**
     * Time left to the next expiry, or null when none is known or it has passed: days from a
     * day out, then hours, then minutes once the hours would read 1h (59m 1s still reads 1h).
     */
    static Left left(Provider provider, long now) {
        long left = provider.nextExpiryAt() - now;
        if (provider.nextExpiryAt() == 0 || left <= 0) {
            return null;
        }
        if (left >= DAY) {
            return new Left(ceil(left, DAY), R.string.credit_days_short, R.plurals.credit_days);
        }
        if (left > HOUR - MINUTE) {
            return new Left(ceil(left, HOUR), R.string.credit_hours_short, R.plurals.credit_hours);
        }
        return new Left(ceil(left, MINUTE), R.string.credit_minutes_short, R.plurals.credit_minutes);
    }

    /** The next expiry is within a day: shown in amber. */
    static boolean soon(Provider provider, long now) {
        return provider.nextExpiryAt() > now && provider.nextExpiryAt() - now <= DAY;
    }

    /** "2 saved resets, next expires in 18 hours" for screen readers. */
    static String describe(Context context, Provider provider, long now) {
        var resources = context.getResources();
        int count = provider.savedResets();
        String description = resources.getQuantityString(R.plurals.saved_resets, count, count);
        Left left = left(provider, now);
        if (left == null) {
            return description;
        }
        String expiry = resources.getQuantityString(left.spoken(), left.count(), left.count());
        return context.getString(R.string.reset_expiry_description, description, expiry);
    }

    private static int ceil(long seconds, long span) {
        return (int) Math.min(99, Math.max(1, (seconds + span - 1) / span));
    }
}
