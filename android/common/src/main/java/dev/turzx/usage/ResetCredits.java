package dev.turzx.usage;

import android.content.Context;

import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.common.R;

/**
 * Saved resets as the phone, its widget and the watch show them: a count on the provider's logo
 * and the next expiry under it, in whole days, then hours in the last day, then "<1h".
 */
final class ResetCredits {
    private static final long HOUR = 3_600;
    private static final long DAY = 86_400;

    private ResetCredits() {}

    /** Whether the provider has saved resets left (Claude and Codex; Antigravity has none). */
    static boolean shown(Provider provider, long now) {
        return provider.savedResets() > 0 && (provider.nextExpiryAt() == 0 || provider.nextExpiryAt() > now);
    }

    /** The count on the logo; more than nine reads 9. */
    static String count(Provider provider) {
        return String.valueOf(Math.min(9, provider.savedResets()));
    }

    /** "10d", "18h" or "<1h" until the next saved reset expires, or null when no expiry is known. */
    static String expiry(Context context, Provider provider, long now) {
        long left = provider.nextExpiryAt() - now;
        if (provider.nextExpiryAt() == 0 || left <= 0) {
            return null;
        }
        if (left < HOUR) {
            return context.getString(R.string.credit_under_hour);
        }
        return left >= DAY ? context.getString(R.string.credit_days_short, ceil(left, DAY))
                : context.getString(R.string.credit_hours_short, ceil(left, HOUR));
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
        long left = provider.nextExpiryAt() - now;
        if (provider.nextExpiryAt() == 0 || left <= 0) {
            return description;
        }
        String expiry;
        if (left < HOUR) {
            expiry = context.getString(R.string.credit_under_hour_description);
        } else if (left >= DAY) {
            int days = ceil(left, DAY);
            expiry = resources.getQuantityString(R.plurals.credit_days, days, days);
        } else {
            int hours = ceil(left, HOUR);
            expiry = resources.getQuantityString(R.plurals.credit_hours, hours, hours);
        }
        return context.getString(R.string.reset_expiry_description, description, expiry);
    }

    private static int ceil(long seconds, long span) {
        return (int) Math.min(99, Math.max(1, (seconds + span - 1) / span));
    }
}
