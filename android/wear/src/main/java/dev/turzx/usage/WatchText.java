package dev.turzx.usage;

import android.content.Context;
import android.graphics.Color;
import android.text.format.DateUtils;

import dev.turzx.usage.common.R;

final class WatchText {
    static String setup(Context context, WatchStore.Reading reading) {
        return context.getString(switch (reading.state()) {
            case WatchLink.UNPAIRED -> dev.turzx.usage.wear.R.string.connect_desktop_on_phone;
            case WatchLink.CONNECTED -> reading.stale() ? dev.turzx.usage.wear.R.string.watch_desktop_unavailable
                    : dev.turzx.usage.wear.R.string.waiting_for_desktop;
            default -> dev.turzx.usage.wear.R.string.enable_watch_sync;
        });
    }

    static boolean hasUnavailableTimestamp(long fetchedAt, long now) {
        return fetchedAt <= 0 || now - fetchedAt < -RefreshCadence.MINUTE_MILLIS;
    }

    /** "Just now", "4 min. ago", or "Cached · 2 hr. ago"; never an age for a missing or future-skewed timestamp. */
    static String status(Context context, WatchStore.Reading reading) {
        long now = System.currentTimeMillis();
        if (hasUnavailableTimestamp(reading.fetchedAt(), now)) {
            return context.getString(dev.turzx.usage.wear.R.string.watch_desktop_unavailable);
        }
        String age = now - reading.fetchedAt() < DateUtils.MINUTE_IN_MILLIS
                ? context.getString(dev.turzx.usage.wear.R.string.watch_just_now)
                : DateUtils.getRelativeTimeSpanString(Math.min(reading.fetchedAt(), now), now, DateUtils.MINUTE_IN_MILLIS,
                        DateUtils.FORMAT_ABBREV_RELATIVE).toString();
        return context.getString(reading.stale() ? dev.turzx.usage.wear.R.string.watch_cached : dev.turzx.usage.wear.R.string.watch_updated, age);
    }

    /**
     * The countdown in at most five characters, as on the desktop: "6d04h", "23h", "4h05m", "45m".
     * A reset that is due reads "now", which fits beside the percentage.
     */
    static String reset(Context context, UsageSnapshot.Quota quota, long now) {
        if (quota.resetDue(now)) {
            return context.getString(dev.turzx.usage.wear.R.string.watch_reset_now);
        }
        int minutes = quota.minutesUntilReset(now);
        if (minutes < 0) {
            return "";
        }
        if (minutes >= 24 * 60) {
            return context.getString(R.string.days_hours, minutes / (24 * 60), minutes / 60 % 24);
        }
        if (minutes >= 10 * 60) {
            return context.getString(dev.turzx.usage.wear.R.string.watch_hours, minutes / 60);
        }
        return minutes >= 60 ? context.getString(R.string.hours_minutes, minutes / 60, minutes % 60)
                : context.getString(R.string.minutes_short, minutes);
    }

    static String elapsed(Context context, UsageSnapshot.Agent agent, long now) {
        long minutes = agent.elapsedMinutes(now);
        return minutes < 60 ? context.getString(R.string.minutes_short, minutes)
                : context.getString(R.string.hours_minutes, minutes / 60, minutes % 60);
    }

    static String topic(Context context, UsageSnapshot.Agent agent) {
        return agent.topic().isEmpty() ? context.getString(agent.toolLabel()) : agent.topic();
    }

    static int vendorColor(int name) {
        if (name == R.string.claude) {
            return R.color.claude;
        }
        if (name == R.string.codex) {
            return R.color.codex;
        }
        return name == R.string.antigravity ? R.color.gemini : R.color.text_secondary;
    }

    /** Secondary ink tinted toward the vendor colour, as on the phone's agent rows. */
    static int vendorInk(Context context, int toolLabel) {
        int base = context.getColor(R.color.text_secondary);
        int vendor = context.getColor(vendorColor(toolLabel));
        float amount = 0.6f;
        int r = Math.round(Color.red(base) * (1 - amount) + Color.red(vendor) * amount);
        int g = Math.round(Color.green(base) * (1 - amount) + Color.green(vendor) * amount);
        int b = Math.round(Color.blue(base) * (1 - amount) + Color.blue(vendor) * amount);
        return Color.rgb(r, g, b);
    }

    /** "Opus 5.5", or the tool name if unknown; the fork and effort tail are drawn after it. */
    static String model(Context context, UsageSnapshot.Agent agent) {
        return agent.model().isEmpty() ? context.getString(agent.toolLabel()) : agent.model();
    }

    private WatchText() {}
}
