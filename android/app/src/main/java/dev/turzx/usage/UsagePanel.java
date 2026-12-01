package dev.turzx.usage;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Build;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.TextUtils;
import android.text.format.DateUtils;
import android.text.style.ForegroundColorSpan;
import android.text.style.RelativeSizeSpan;
import android.text.style.StyleSpan;
import android.util.TypedValue;
import android.view.View;
import android.widget.RemoteViews;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

import dev.turzx.usage.UsageSnapshot.Agent;
import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.UsageSnapshot.Quota;

final class UsagePanel {
    private static final int[] CREDIT_TICKS = {R.id.credit_one, R.id.credit_two, R.id.credit_three};
    private static final int MAX_AGENT_ROWS = 8;
    /** Panels at least this wide (the 5-column widget) get larger quota text. */
    private static final int WIDE_PANEL_DP = 380;

    static RemoteViews create(Context context, DesktopData.Reading reading) {
        int appWidth = context.getResources().getConfiguration().screenWidthDp
                - 2 * dp(context, R.dimen.dashboard_page_padding);
        return render(context, reading, appWidth, 0);
    }

    static RemoteViews widget(Context context, DesktopData.Reading reading, int widthDp, int heightDp) {
        return render(context, reading, widthDp, heightDp);
    }

    private static RemoteViews render(Context context, DesktopData.Reading reading, int width, int widgetHeight) {
        boolean widget = widgetHeight > 0;
        RemoteViews panel = new RemoteViews(context.getPackageName(), R.layout.usage_panel);
        panel.removeAllViews(R.id.provider_list);
        long now = System.currentTimeMillis();
        UsageSnapshot snapshot = reading.snapshot();
        List<Provider> providers = snapshot == null ? Collections.emptyList() : snapshot.providers;
        boolean roomy = width >= WIDE_PANEL_DP;
        for (Provider provider : providers) {
            addProviderRows(context, panel, provider, now / 1000, roomy, reading.stale());
        }
        CharSequence status;
        if (!reading.paired()) {
            status = context.getString(R.string.sample_data);
        } else if (snapshot == null) {
            status = context.getString(reading.stale() ? R.string.desktop_unavailable : R.string.connecting);
        } else if (reading.stale()) {
            CharSequence age = DateUtils.getRelativeTimeSpanString(
                    reading.updatedAt(), now, DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE);
            status = context.getString(R.string.cached_reading, age);
        } else if (snapshot.providers.isEmpty()) {
            status = context.getString(R.string.no_usage);
        } else if (snapshot.providers.stream().anyMatch(Provider::stale)) {
            status = context.getString(R.string.stale_usage);
        } else {
            int flags = DateUtils.FORMAT_SHOW_TIME;
            if (!DateUtils.isToday(reading.updatedAt())) {
                flags |= DateUtils.FORMAT_SHOW_DATE | DateUtils.FORMAT_ABBREV_MONTH | DateUtils.FORMAT_NO_YEAR;
            }
            String fetched = DateUtils.formatDateTime(context, reading.updatedAt(), flags);
            status = context.getString(R.string.live_usage, fetched);
        }
        panel.setTextViewText(R.id.panel_status, status);
        if (widget) {
            panel.setViewVisibility(R.id.widget_refresh, reading.paired() ? View.VISIBLE : View.GONE);
        }
        if (widget || reading.paired()) {
            addAgents(context, panel, snapshot, agentSpace(context, widgetHeight, providers),
                    now / 1000, widget, reading.stale());
        }
        return panel;
    }

    /** Height left for agent rows in a widget of the given height, in dp. */
    private static int agentSpace(Context context, int widgetHeight, List<Provider> providers) {
        if (widgetHeight == 0) {
            return Integer.MAX_VALUE;
        }
        float scale = Math.max(1f, context.getResources().getConfiguration().fontScale);
        int rows = 0;
        for (Provider provider : providers) {
            rows += provider.argon() != null ? 2 : 1;
        }
        int used = dp(context, R.dimen.panel_header_height)
                + rows * (dp(context, R.dimen.provider_row_height) + dp(context, R.dimen.provider_row_gap))
                + dp(context, R.dimen.agent_header_height)
                + dp(context, R.dimen.agent_divider_height)
                + 2 * dp(context, R.dimen.agent_divider_margin)
                + 2 * dp(context, R.dimen.panel_padding_vertical);
        return Math.round(widgetHeight / scale) - used;
    }

    private static int dp(Context context, int dimension) {
        return Math.round(context.getResources().getDimension(dimension)
                / context.getResources().getDisplayMetrics().density);
    }

    /** The vendor's brand colour, for tinting agent rows. */
    private static int vendorColor(Context context, int name) {
        if (name == dev.turzx.usage.common.R.string.claude) {
            return context.getColor(dev.turzx.usage.common.R.color.claude);
        } else if (name == dev.turzx.usage.common.R.string.codex) {
            return context.getColor(dev.turzx.usage.common.R.color.codex);
        } else if (name == dev.turzx.usage.common.R.string.antigravity) {
            return context.getColor(dev.turzx.usage.common.R.color.gemini);
        }
        return context.getColor(dev.turzx.usage.common.R.color.text_secondary);
    }

    /** Mixes {@code amount} of {@code color} into {@code base}, both opaque. */
    private static int blend(int base, int color, float amount) {
        int r = Math.round(Color.red(base) + (Color.red(color) - Color.red(base)) * amount);
        int g = Math.round(Color.green(base) + (Color.green(color) - Color.green(base)) * amount);
        int b = Math.round(Color.blue(base) + (Color.blue(color) - Color.blue(base)) * amount);
        return Color.rgb(r, g, b);
    }

    private static int icon(int name) {
        if (name == dev.turzx.usage.common.R.string.claude) {
            return dev.turzx.usage.common.R.drawable.logo_claude;
        } else if (name == dev.turzx.usage.common.R.string.codex) {
            return dev.turzx.usage.common.R.drawable.logo_codex;
        } else if (name == dev.turzx.usage.common.R.string.antigravity) {
            return dev.turzx.usage.common.R.drawable.logo_agy;
        }
        return 0;
    }

    private static void addAgents(Context context, RemoteViews panel, UsageSnapshot snapshot,
                                  int height, long now, boolean widget, boolean cached) {
        panel.setViewVisibility(R.id.widget_agents, View.VISIBLE);
        panel.removeAllViews(R.id.agent_list);
        if (snapshot == null || snapshot.agentObservedAt == 0) {
            panel.setTextViewText(R.id.agents_summary, context.getString(R.string.agents_unavailable));
            return;
        }
        boolean stale = cached || snapshot.agentsStale;
        long observedAt = Math.min(snapshot.agentObservedAt, now);
        CharSequence lastSeen = stale
                ? DateUtils.getRelativeTimeSpanString(observedAt * 1000, now * 1000,
                        DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE) : "";
        if (snapshot.agentCount == 0) {
            panel.setTextViewText(R.id.agents_summary, stale
                    ? context.getString(R.string.agents_last_seen, lastSeen) : context.getString(R.string.no_agents));
            return;
        }
        List<Agent> sessions = new ArrayList<>(snapshot.agents);
        sessions.sort(Comparator.comparing(Agent::state));
        // Two-line rows while they fit; otherwise as many one-line rows as possible, with the
        // leftover height spent on giving the first few sessions their second line.
        int rowLimit = widget ? Math.min(MAX_AGENT_ROWS, sessions.size()) : sessions.size();
        int compactHeight = dp(context, R.dimen.agent_row_compact_height);
        int fullHeight = dp(context, R.dimen.agent_row_height);
        int shown = Math.max(0, Math.min(rowLimit, height / compactHeight));
        int fullRows = widget ? Math.min(shown,
                Math.max(0, height - shown * compactHeight) / (fullHeight - compactHeight)) : shown;
        int total = snapshot.agentCount;
        UsageSnapshot.AgentCounts counts = snapshot.agentCounts;
        List<String> activity = new ArrayList<>(3);
        if (counts.waiting() > 0) {
            activity.add(context.getResources().getQuantityString(R.plurals.agent_count_waiting,
                    counts.waiting(), counts.waiting()));
        }
        if (counts.working() > 0) {
            activity.add(context.getResources().getQuantityString(R.plurals.agent_count_working,
                    counts.working(), counts.working()));
        }
        if (counts.idle() > 0) {
            activity.add(context.getResources().getQuantityString(R.plurals.agent_count_idle,
                    counts.idle(), counts.idle()));
        }
        String count = stale ? context.getString(R.string.agents_last_seen, lastSeen)
                : activity.isEmpty() ? context.getResources().getQuantityString(R.plurals.agent_count, total, total)
                : TextUtils.join(context.getString(R.string.agent_status_separator), activity);
        panel.setTextViewText(R.id.agents_summary, shown < total
                ? context.getString(R.string.agent_row_overflow, count, total - shown) : count);
        for (int index = 0; index < shown; index++) {
            panel.addView(R.id.agent_list, agentView(context, sessions.get(index),
                    stale ? observedAt : now, index < fullRows, stale));
        }
    }

    private static RemoteViews agentView(Context context, Agent agent, long now, boolean full, boolean stale) {
        RemoteViews view = new RemoteViews(context.getPackageName(),
                full ? R.layout.widget_agent : R.layout.widget_agent_compact);
        String name = context.getString(agent.toolLabel());
        UsageSnapshot.AgentState agentState = stale ? UsageSnapshot.AgentState.UNKNOWN : agent.state();
        String state = context.getString(agentState.label);
        long minutes = agent.elapsedMinutes(now);
        String duration = minutes < 60
                ? context.getString(dev.turzx.usage.common.R.string.minutes_short, minutes)
                : context.getString(dev.turzx.usage.common.R.string.hours_minutes, minutes / 60, minutes % 60);
        int logo = icon(agent.toolLabel());
        if (logo != 0) {
            view.setImageViewResource(R.id.agent_icon, logo);
        } else {
            view.setViewVisibility(R.id.agent_icon, View.INVISIBLE);
        }
        view.setViewVisibility(switch (agentState) {
            case WORKING -> R.id.agent_pulse_working;
            case WAITING -> R.id.agent_pulse_waiting;
            case IDLE, UNKNOWN -> R.id.agent_dot_idle;
        }, View.VISIBLE);
        int vendor = vendorColor(context, agent.toolLabel());
        int vendorInk = blend(context.getColor(dev.turzx.usage.common.R.color.text_secondary), vendor, 0.6f);
        boolean hasTopic = !agent.topic().isEmpty();
        String topic = hasTopic ? agent.topic() : name;
        String model = agent.model();
        if (!model.isEmpty() && !agent.effort().isEmpty()) {
            model = context.getString(R.string.agent_model_effort, model, agent.effort());
        }
        if (full) {
            view.setTextViewText(R.id.agent_topic, topic);
            view.setTextViewText(R.id.agent_model, model.isEmpty() ? state : model);
            view.setTextColor(R.id.agent_model, vendorInk);
        } else if (!agent.model().isEmpty()) {
            SpannableString line = new SpannableString(topic + "  " + agent.model());
            int start = topic.length() + 2;
            line.setSpan(new ForegroundColorSpan(vendorInk),
                    start, line.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            line.setSpan(new RelativeSizeSpan(0.8f), start, line.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            view.setTextViewText(R.id.agent_topic, line);
        } else {
            view.setTextViewText(R.id.agent_topic, topic);
        }
        view.setTextViewText(R.id.agent_elapsed, duration);
        int contextPercent = agent.contextPercent();
        if (contextPercent >= 0) {
            view.setViewVisibility(R.id.agent_context_bar, View.VISIBLE);
            view.setProgressBar(R.id.agent_context_bar, 100, contextPercent, false);
            if (Build.VERSION.SDK_INT >= 31) {
                int color = contextPercent >= 85 ? context.getColor(dev.turzx.usage.common.R.color.agent_waiting) : vendor;
                view.setColorStateList(R.id.agent_context_bar, "setProgressTintList", ColorStateList.valueOf(color));
            }
        }
        String description = context.getString(R.string.agent_row_description, name, state, duration);
        if (hasTopic) {
            description = context.getString(R.string.agent_row_detail, agent.topic(), description);
        }
        if (!model.isEmpty()) {
            description = context.getString(R.string.agent_row_detail, description, model);
        }
        if (contextPercent >= 0) {
            String detail = context.getString(R.string.agent_context_description,
                    context.getString(R.string.agent_context_percent, contextPercent));
            description = context.getString(R.string.agent_row_detail, description, detail);
        }
        view.setContentDescription(R.id.widget_agent, description);
        return view;
    }

    private static void addProviderRows(Context context, RemoteViews panel, Provider provider, long now,
                                        boolean roomy, boolean cached) {
        RemoteViews row = new RemoteViews(context.getPackageName(), R.layout.usage_provider);
        int color = context.getColor(provider.color());
        String name = context.getString(provider.name());
        boolean stale = (provider.stale() || cached) && (provider.shortWindow() != null
                || provider.weeklyWindow() != null || provider.argon() != null);
        row.setImageViewResource(R.id.provider_icon, icon(provider.name()));
        row.setContentDescription(R.id.provider_icon, stale ? context.getString(R.string.stale_provider, name) : name);
        if (stale) {
            row.setInt(R.id.provider_icon, "setImageAlpha", 90);
        }
        row.addView(R.id.quota_first, quotaView(context, provider.shortWindow(), dev.turzx.usage.common.R.string.short_window,
                color, now, roomy));
        row.addView(R.id.quota_second, quotaView(context, provider.weeklyWindow(), dev.turzx.usage.common.R.string.weekly_window,
                color, now, roomy));
        setCredits(context, row, provider, now);
        panel.addView(R.id.provider_list, row);
        if (provider.argon() != null) {
            RemoteViews argon = new RemoteViews(context.getPackageName(), R.layout.usage_provider);
            argon.addView(R.id.quota_first, quotaView(context, provider.argon(), dev.turzx.usage.common.R.string.argon,
                    context.getColor(dev.turzx.usage.common.R.color.argon), now, roomy));
            panel.addView(R.id.provider_list, argon);
        }
    }

    private static void setCredits(Context context, RemoteViews view, Provider provider, long now) {
        if (provider.savedResets() <= 0 || (provider.nextExpiryAt() > 0 && provider.nextExpiryAt() <= now)) {
            return;
        }
        view.setViewVisibility(R.id.reset_credits, View.VISIBLE);
        int count = provider.savedResets();
        long remaining = provider.nextExpiryAt() - now;
        String description = context.getResources().getQuantityString(R.plurals.saved_resets, count, count);
        if (remaining > 0) {
            int days = (int) Math.min(99, (remaining + 86_399) / 86_400);
            view.setTextViewText(R.id.credit_expiry, context.getString(R.string.credit_days_short, days));
            String expiry = context.getResources().getQuantityString(R.plurals.credit_days, days, days);
            description = context.getString(R.string.reset_expiry_description, description, expiry);
        }
        view.setContentDescription(R.id.reset_credits, description);
        for (int index = 0; index < CREDIT_TICKS.length; index++) {
            view.setViewVisibility(CREDIT_TICKS[index], index < count ? View.VISIBLE : View.GONE);
        }
    }

    private static RemoteViews quotaView(Context context, Quota quota, int label, int color, long now,
                                         boolean roomy) {
        RemoteViews view = new RemoteViews(context.getPackageName(), R.layout.usage_quota);
        if (roomy) {
            view.setTextViewTextSize(R.id.pool_usage, TypedValue.COMPLEX_UNIT_SP, 21);
            view.setTextViewTextSize(R.id.quota_timer, TypedValue.COMPLEX_UNIT_SP, 16);
        }
        CharSequence usage = usageLabel(context, quota, label);
        view.setTextViewText(R.id.pool_usage, usage);
        if (quota == null) {
            view.setContentDescription(R.id.quota_row, usage);
            return view;
        }
        if (label == dev.turzx.usage.common.R.string.argon) {
            view.setTextColor(R.id.pool_usage, color);
        }
        int minutes = quota.minutesUntilReset(now);
        boolean due = quota.resetDue(now);
        String timer = due ? context.getString(dev.turzx.usage.common.R.string.quota_reset_due)
                : minutes < 0 ? "" : resetTime(context, minutes);
        view.setTextViewText(R.id.quota_timer, timer);
        view.setContentDescription(R.id.quota_row, due
                ? context.getString(R.string.agent_row_detail, usage, timer) : minutes < 0 ? usage
                : context.getString(R.string.quota_description, context.getString(label), quota.usedPercent(), timer));
        view.setProgressBar(R.id.quota_bar, 1000, quota.usedPercent() * 10, false);
        if (quota.pacePercent() >= 0) {
            view.setInt(R.id.quota_bar, "setSecondaryProgress", Math.max(4, quota.pacePercent() * 10));
        }
        if (Build.VERSION.SDK_INT >= 31) {
            view.setColorStateList(R.id.quota_bar, "setProgressTintList", ColorStateList.valueOf(color));
        }
        return view;
    }

    /** "5h 43%" with a smaller window label and the percentage in bold primary ink. */
    private static CharSequence usageLabel(Context context, Quota quota, int label) {
        String window = context.getString(label);
        if (quota == null) {
            return context.getString(R.string.window_unavailable, window);
        }
        String text = context.getString(R.string.window_usage, window, quota.usedPercent());
        SpannableString highlighted = new SpannableString(text);
        int digits = text.lastIndexOf(' ') + 1;
        highlighted.setSpan(new RelativeSizeSpan(0.78f), 0, digits, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        highlighted.setSpan(new ForegroundColorSpan(context.getColor(dev.turzx.usage.common.R.color.text_primary)),
                digits, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        highlighted.setSpan(new StyleSpan(Typeface.BOLD), digits, text.length(),
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return highlighted;
    }

    private static String resetTime(Context context, int minutes) {
        if (minutes >= 24 * 60) {
            return context.getString(dev.turzx.usage.common.R.string.days_hours, minutes / (24 * 60), (minutes / 60) % 24);
        }
        return context.getString(dev.turzx.usage.common.R.string.hours_minutes, minutes / 60, minutes % 60);
    }

    private UsagePanel() {}
}
