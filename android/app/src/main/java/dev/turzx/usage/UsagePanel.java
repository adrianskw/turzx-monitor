package dev.turzx.usage;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.net.Uri;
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
        // The app, and a widget with height to spare after every agent row, get taller provider rows.
        boolean tall = !widget || agentSpace(context, widgetHeight, providers, false)
                - agentRowsWanted(context, snapshot) >= providerRows(providers) * tallExtra(context);
        // The window labels sit once above the columns, as on the watch, not on every quota.
        panel.setViewVisibility(R.id.usage_columns, providers.isEmpty() ? View.GONE : View.VISIBLE);
        for (Provider provider : providers) {
            addProviderRows(context, panel, provider, now / 1000, roomy, tall, reading.stale());
        }
        CharSequence status;
        if (!reading.paired()) {
            status = context.getString(R.string.sample_data);
        } else if (snapshot == null || reading.updatedAt() <= 0) {
            status = context.getString(reading.stale() ? R.string.desktop_unavailable : R.string.connecting);
        } else if (reading.stale()) {
            long shownAt = Math.min(reading.updatedAt(), now);
            CharSequence age = DateUtils.getRelativeTimeSpanString(
                    shownAt, now, DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE);
            status = context.getString(R.string.cached_reading, age);
        } else if (snapshot.providers.isEmpty()) {
            status = context.getString(R.string.no_usage);
        } else if (snapshot.providers.stream().anyMatch(Provider::stale)) {
            status = context.getString(R.string.stale_usage);
        } else {
            long shownAt = Math.min(reading.updatedAt(), now);
            int flags = DateUtils.FORMAT_SHOW_TIME;
            if (!DateUtils.isToday(shownAt)) {
                flags |= DateUtils.FORMAT_SHOW_DATE | DateUtils.FORMAT_ABBREV_MONTH | DateUtils.FORMAT_NO_YEAR;
            }
            String fetched = DateUtils.formatDateTime(context, shownAt, flags);
            status = context.getString(R.string.live_usage, fetched);
        }
        panel.setTextViewText(R.id.panel_status, status);
        if (widget) {
            panel.setViewVisibility(R.id.widget_refresh, reading.paired() ? View.VISIBLE : View.GONE);
        }
        if (widget || reading.paired()) {
            addAgents(context, panel, snapshot, agentSpace(context, widgetHeight, providers, tall),
                    now / 1000, widget, reading.stale(), reading.paired());
        }
        return panel;
    }

    /** Height left for agent rows in a widget of the given height, in dp. */
    private static int agentSpace(Context context, int widgetHeight, List<Provider> providers, boolean tall) {
        if (widgetHeight == 0) {
            return Integer.MAX_VALUE;
        }
        float scale = Math.max(1f, context.getResources().getConfiguration().fontScale);
        int rowPitch = tall ? dp(context, R.dimen.provider_row_height_tall) + dp(context, R.dimen.provider_row_gap_tall)
                : dp(context, R.dimen.provider_row_height) + dp(context, R.dimen.provider_row_gap);
        int fixedOverhead = dp(context, R.dimen.panel_header_height)
                + (providers.isEmpty() ? 0 : dp(context, R.dimen.usage_columns_height))
                + dp(context, R.dimen.agent_header_height)
                + dp(context, R.dimen.agent_divider_height)
                + 2 * dp(context, R.dimen.agent_divider_margin)
                + 2 * dp(context, R.dimen.panel_padding_vertical);
        return computeAgentSpace(widgetHeight, scale, providerRows(providers), rowPitch, fixedOverhead);
    }

    static int computeAgentSpace(int widgetHeight, float fontScale, int providerRows, int rowPitch, int fixedOverhead) {
        if (widgetHeight <= 0) {
            return Integer.MAX_VALUE;
        }
        float safeScale = Math.max(1f, fontScale);
        return Math.round(widgetHeight / safeScale) - (fixedOverhead + providerRows * rowPitch);
    }

    /** Provider rows in the panel: Antigravity's Argon pool takes a second one. */
    static int providerRows(List<Provider> providers) {
        int rows = 0;
        for (Provider provider : providers) {
            rows += provider.argon() != null ? 2 : 1;
        }
        return rows;
    }

    /** Extra height a tall provider row takes, gap included, in dp. */
    private static int tallExtra(Context context) {
        return dp(context, R.dimen.provider_row_height_tall) + dp(context, R.dimen.provider_row_gap_tall)
                - dp(context, R.dimen.provider_row_height) - dp(context, R.dimen.provider_row_gap);
    }

    /** Height every listed agent would take on two-line rows, in dp. */
    private static int agentRowsWanted(Context context, UsageSnapshot snapshot) {
        int sessions = snapshot == null || snapshot.agentObservedAt == 0 ? 0
                : Math.min(MAX_AGENT_ROWS, snapshot.agentCount);
        return sessions * dp(context, R.dimen.agent_row_height);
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
                                  int height, long now, boolean widget, boolean cached, boolean paired) {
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
        int[] rowCounts = computeAgentRowCounts(sessions.size(), MAX_AGENT_ROWS, height,
                dp(context, R.dimen.agent_row_compact_height),
                dp(context, R.dimen.agent_row_height), widget);
        int shown = rowCounts[0];
        int fullRows = rowCounts[1];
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
        boolean codexThreads = paired && sessions.subList(0, shown).stream()
                .filter(agent -> agent.toolLabel() == dev.turzx.usage.common.R.string.codex
                        && !agent.remoteId().isEmpty())
                .findFirst()
                .map(agent -> openLink(agent.phoneUrl()).resolveActivity(context.getPackageManager()) != null)
                .orElse(false);
        for (int index = 0; index < shown; index++) {
            Agent agent = sessions.get(index);
            RemoteViews row = agentView(context, agent, stale ? observedAt : now, index < fullRows, stale);
            String url = agentOpenUrl(agent, paired, codexThreads);
            if (url != null) {
                // Android includes the URI in PendingIntent identity. Titles and row order can change.
                row.setOnClickPendingIntent(R.id.widget_agent, PendingIntent.getActivity(
                        context, 0, openLink(url), PendingIntent.FLAG_IMMUTABLE));
            }
            panel.addView(R.id.agent_list, row);
        }
    }

    static String agentOpenUrl(Agent agent, boolean paired, boolean codexThreads) {
        if (!paired) {
            return null;
        }
        if (!codexThreads && agent.toolLabel() == dev.turzx.usage.common.R.string.codex) {
            return Agent.phoneUrlFor(agent.toolLabel(), null);
        }
        return agent.phoneUrl();
    }

    private static Intent openLink(String url) {
        return new Intent(Intent.ACTION_VIEW, Uri.parse(url))
                .addCategory(Intent.CATEGORY_BROWSABLE)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    static int[] computeAgentRowCounts(int totalSessions, int maxRows, int height,
                                       int compactHeight, int fullHeight, boolean widget) {
        int rowLimit = widget ? Math.min(maxRows, totalSessions) : totalSessions;
        int shown = compactHeight <= 0 ? rowLimit
                : Math.max(0, Math.min(rowLimit, height / compactHeight));
        int fullRows = !widget ? shown
                : fullHeight <= compactHeight ? shown
                : Math.min(shown, Math.max(0, height - shown * compactHeight) / (fullHeight - compactHeight));
        return new int[] {shown, fullRows};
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
        if (full) {
            // "4 Neon", the orchestrator fork, then " · high"
            view.setTextViewText(R.id.agent_topic, topic);
            view.setTextViewText(R.id.agent_model, model.isEmpty() ? state : model);
            view.setTextColor(R.id.agent_model, vendorInk);
            if (agent.orchestrator() && !model.isEmpty()) {
                view.setViewVisibility(R.id.agent_fork, View.VISIBLE);
                view.setInt(R.id.agent_fork, "setColorFilter", vendorInk);
            }
            CharSequence tail = agent.effortTail(context, 1f, true);
            if (tail.length() > 0) {
                view.setViewVisibility(R.id.agent_effort, View.VISIBLE);
                view.setTextViewText(R.id.agent_effort, tail);
                view.setTextColor(R.id.agent_effort, vendorInk);
            }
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
            description = context.getString(R.string.agent_row_detail, description, agent.modelDescription(context));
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
                                        boolean roomy, boolean tall, boolean cached) {
        int layout = tall ? R.layout.usage_provider_tall : R.layout.usage_provider;
        RemoteViews row = new RemoteViews(context.getPackageName(), layout);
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
                color, now, roomy, tall));
        row.addView(R.id.quota_second, quotaView(context, provider.weeklyWindow(), dev.turzx.usage.common.R.string.weekly_window,
                color, now, roomy, tall));
        setCredits(context, row, provider, now);
        panel.addView(R.id.provider_list, row);
        if (provider.argon() != null) {
            RemoteViews argon = new RemoteViews(context.getPackageName(), layout);
            argon.addView(R.id.quota_first, quotaView(context, provider.argon(), dev.turzx.usage.common.R.string.argon,
                    context.getColor(dev.turzx.usage.common.R.color.argon), now, roomy, tall));
            panel.addView(R.id.provider_list, argon);
        }
    }

    /** The saved-reset count on the icon and the next expiry under it, as on the watch (ResetCredits). */
    private static void setCredits(Context context, RemoteViews view, Provider provider, long now) {
        if (!ResetCredits.shown(provider, now)) {
            return;
        }
        view.setViewVisibility(R.id.credit_count, View.VISIBLE);
        view.setTextViewText(R.id.credit_count, ResetCredits.count(provider));
        String expiry = ResetCredits.expiry(context, provider, now);
        if (expiry != null) {
            view.setViewVisibility(R.id.credit_expiry, View.VISIBLE);
            view.setTextViewText(R.id.credit_expiry, expiry);
            view.setTextColor(R.id.credit_expiry, context.getColor(ResetCredits.soon(provider, now)
                    ? dev.turzx.usage.common.R.color.agent_waiting : dev.turzx.usage.common.R.color.credit));
        }
        view.setContentDescription(R.id.credit_count, ResetCredits.describe(context, provider, now));
    }

    private static RemoteViews quotaView(Context context, Quota quota, int label, int color, long now,
                                         boolean roomy, boolean tall) {
        RemoteViews view = new RemoteViews(context.getPackageName(),
                tall ? R.layout.usage_quota_tall : R.layout.usage_quota);
        if (roomy) {
            // A size up on the widest panels (the 5-column widget).
            view.setTextViewTextSize(R.id.pool_usage, TypedValue.COMPLEX_UNIT_SP, tall ? 32 : 27);
            view.setTextViewTextSize(R.id.quota_timer, TypedValue.COMPLEX_UNIT_SP, tall ? 18 : 16);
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
        String window = context.getString(label);
        view.setContentDescription(R.id.quota_row, due
                ? context.getString(R.string.agent_row_detail,
                        context.getString(R.string.window_usage, window, quota.usedPercent()), timer)
                : minutes < 0 ? context.getString(R.string.window_usage, window, quota.usedPercent())
                : context.getString(R.string.quota_description, window, quota.usedPercent(), timer));
        view.setProgressBar(R.id.quota_bar, 1000, quota.usedPercent() * 10, false);
        if (quota.pacePercent() >= 0) {
            view.setInt(R.id.quota_bar, "setSecondaryProgress", Math.max(4, quota.pacePercent() * 10));
        }
        if (Build.VERSION.SDK_INT >= 31) {
            view.setColorStateList(R.id.quota_bar, "setProgressTintList", ColorStateList.valueOf(color));
        }
        return view;
    }

    /**
     * "43%" in bold, with red reserved for an exhausted window. Headers name the 5h and 7d
     * columns. The Argon row keeps a smaller "Argon" label.
     */
    private static CharSequence usageLabel(Context context, Quota quota, int label) {
        boolean labelled = label == dev.turzx.usage.common.R.string.argon;
        String window = context.getString(label);
        if (quota == null) {
            return labelled ? context.getString(R.string.window_unavailable, window) : "—";
        }
        String text = labelled ? context.getString(R.string.window_usage, window, quota.shownPercent())
                : context.getString(R.string.percent, quota.shownPercent());
        SpannableString highlighted = new SpannableString(text);
        int digits = labelled ? text.lastIndexOf(' ') + 1 : 0;
        if (labelled) {
            highlighted.setSpan(new RelativeSizeSpan(0.72f), 0, digits, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        highlighted.setSpan(new ForegroundColorSpan(context.getColor(quota.percentTextColor())),
                digits, text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        highlighted.setSpan(new StyleSpan(Typeface.BOLD), digits, text.length(),
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return highlighted;
    }

    static String resetTime(Context context, int minutes) {
        minutes = Math.max(0, minutes);
        if (minutes >= 24 * 60) {
            return context.getString(dev.turzx.usage.common.R.string.days_hours, minutes / (24 * 60), (minutes / 60) % 24);
        }
        if (minutes < 60) {
            return context.getString(dev.turzx.usage.common.R.string.minutes_short, minutes);
        }
        return context.getString(dev.turzx.usage.common.R.string.hours_minutes, minutes / 60, minutes % 60);
    }

    private UsagePanel() {}
}
