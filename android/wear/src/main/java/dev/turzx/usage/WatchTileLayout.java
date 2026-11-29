package dev.turzx.usage;

import static androidx.wear.protolayout.ColorBuilders.argb;
import static androidx.wear.protolayout.DimensionBuilders.dp;
import static androidx.wear.protolayout.DimensionBuilders.expand;
import static androidx.wear.protolayout.DimensionBuilders.sp;
import static androidx.wear.protolayout.LayoutElementBuilders.FONT_WEIGHT_BOLD;
import static androidx.wear.protolayout.LayoutElementBuilders.FONT_WEIGHT_NORMAL;
import static androidx.wear.protolayout.LayoutElementBuilders.HORIZONTAL_ALIGN_CENTER;
import static androidx.wear.protolayout.LayoutElementBuilders.HORIZONTAL_ALIGN_END;
import static androidx.wear.protolayout.LayoutElementBuilders.HORIZONTAL_ALIGN_START;
import static androidx.wear.protolayout.LayoutElementBuilders.TEXT_ALIGN_CENTER;
import static androidx.wear.protolayout.LayoutElementBuilders.TEXT_ALIGN_START;
import static androidx.wear.protolayout.LayoutElementBuilders.TEXT_OVERFLOW_ELLIPSIZE;
import static androidx.wear.protolayout.LayoutElementBuilders.VERTICAL_ALIGN_BOTTOM;
import static androidx.wear.protolayout.LayoutElementBuilders.VERTICAL_ALIGN_CENTER;
import static androidx.wear.protolayout.LayoutElementBuilders.VERTICAL_ALIGN_TOP;

import android.content.Context;

import androidx.wear.protolayout.ActionBuilders.LoadAction;
import androidx.wear.protolayout.LayoutElementBuilders.Box;
import androidx.wear.protolayout.LayoutElementBuilders.Column;
import androidx.wear.protolayout.LayoutElementBuilders.FontStyle;
import androidx.wear.protolayout.LayoutElementBuilders.Image;
import androidx.wear.protolayout.LayoutElementBuilders.LayoutElement;
import androidx.wear.protolayout.LayoutElementBuilders.Row;
import androidx.wear.protolayout.LayoutElementBuilders.Spacer;
import androidx.wear.protolayout.LayoutElementBuilders.Text;
import androidx.wear.protolayout.ModifiersBuilders.Background;
import androidx.wear.protolayout.ModifiersBuilders.Border;
import androidx.wear.protolayout.ModifiersBuilders.Clickable;
import androidx.wear.protolayout.ModifiersBuilders.Corner;
import androidx.wear.protolayout.ModifiersBuilders.Modifiers;
import androidx.wear.protolayout.ModifiersBuilders.Semantics;

import java.util.ArrayList;
import java.util.Comparator;

import dev.turzx.usage.UsageSnapshot.Agent;
import dev.turzx.usage.UsageSnapshot.Provider;
import dev.turzx.usage.UsageSnapshot.Quota;
import dev.turzx.usage.common.R;

/**
 * Tiles for a round watch, laid out against the circle. The full-width rows sit in a band centred
 * on the screen, where the circle is widest; the narrower header and footer go above and below it.
 * Rows carry no card backgrounds, so nothing has corners for the bezel to cut off.
 */
final class WatchTileLayout {
    static final String REFRESH = "refresh";
    private static final int LOGO_COLUMN = 27;
    private static final int CELL_GAP = 8;
    private static final int CREDIT_LINE = 14;
    private static final int BASELINE_LIFT = 3;
    private static final int AGENT_ROW_GAP = 11;
    private static final int BADGE = 26;
    private final Context context;
    private final int width;
    private final int rowWidth;
    private final int agentWidth;
    private final long now = System.currentTimeMillis() / 1000;

    WatchTileLayout(Context context, int screenWidth) {
        this.context = context;
        width = screenWidth > 0 ? screenWidth : 192;
        // Usage rows keep their outermost ink about 114 dp from the centre of the 120 dp circle.
        rowWidth = Math.min(202, width - 38);
        // Agent rows are taller, so the outer ones reach further up and down the curve.
        agentWidth = Math.min(190, width - 50);
    }

    LayoutElement render(WatchStore.Reading reading, boolean agents) {
        var content = new Column.Builder().setWidth(dp(rowWidth)).setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER);
        if (reading.snapshot() == null) {
            content.addContent(text(context.getString(agents ? dev.turzx.usage.wear.R.string.agents_heading : dev.turzx.usage.wear.R.string.usage_heading),
                    15, R.color.text_primary, true, false, 1));
            content.addContent(space(0, 8));
            content.addContent(text(WatchText.setup(context, reading), 15, R.color.text_secondary, false, false, 4));
        } else if (agents) {
            addAgents(content, reading);
        } else {
            addUsage(content, reading);
        }

        // A tap asks the phone for a fresh reading. (The full-screen agent list is disabled for now.)
        var click = new Clickable.Builder().setId(REFRESH).setOnClick(new LoadAction.Builder().build()).build();
        return new Box.Builder().setWidth(expand()).setHeight(expand())
                .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .setModifiers(new Modifiers.Builder().setBackground(background(dev.turzx.usage.wear.R.color.page, 0)).setClickable(click)
                        .build())
                .addContent(content.build()).build();
    }

    /**
     * Each provider is two lines: the logo level with the percentages, then the saved-reset credits
     * level with the bars. Reset times share the percentage's baseline and end flush with their bar.
     * The spacers are set so the visible gaps (label, provider, footer) all come out about 9 dp.
     */
    private void addUsage(Column.Builder content, WatchStore.Reading reading) {
        var providers = reading.snapshot().providers;
        if (providers.isEmpty()) {
            content.addContent(text(context.getString(dev.turzx.usage.wear.R.string.watch_no_usage), 15, R.color.text_secondary,
                    false, false, 2));
            return;
        }
        int cell = (rowWidth - LOGO_COLUMN - CELL_GAP) / 2;
        boolean argonOnly = providers.stream().allMatch(p -> p.shortWindow() == null && p.argon() != null);
        // Column labels once, instead of on every row.
        content.addContent(new Row.Builder().setWidth(dp(rowWidth))
                .addContent(space(LOGO_COLUMN, 0))
                .addContent(cellLabel(argonOnly ? R.string.argon : R.string.short_window, cell))
                .addContent(space(CELL_GAP, 0))
                .addContent(cellLabel(R.string.weekly_window, cell)).build());
        content.addContent(space(0, 2.5f));
        for (int i = 0; i < providers.size(); i++) {
            if (i > 0) {
                content.addContent(space(0, 2.5f));
            }
            addUsageRows(content, providers.get(i), cell, reading.stale());
        }
        String status = providers.stream().anyMatch(Provider::stale) && !reading.stale()
                ? context.getString(dev.turzx.usage.wear.R.string.watch_quota_stale) : WatchText.status(context, reading);
        content.addContent(space(0, 2));
        content.addContent(text(status, 13, R.color.text_secondary, false, false, 1));
    }

    private Box cellLabel(int label, int cell) {
        return new Box.Builder().setWidth(dp(cell)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                .addContent(text(context.getString(label), 12, R.color.text_secondary, false, false, 1)).build();
    }

    private void addUsageRows(Column.Builder content, Provider provider, int cell, boolean cached) {
        // Grey bars for a provider the desktop couldn't read, or a reading the phone couldn't refresh.
        int color = provider.stale() || cached ? R.color.agent_idle : provider.color();
        Quota first = provider.shortWindow() == null ? provider.argon() : provider.shortWindow();
        Quota weekly = provider.weeklyWindow();
        content.addContent(new Row.Builder().setWidth(dp(rowWidth)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(new Box.Builder().setWidth(dp(LOGO_COLUMN)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(logo(provider.name(), 22)).build())
                .addContent(figures(first, cell)).addContent(space(CELL_GAP, 0)).addContent(figures(weekly, cell))
                .build());

        var credits = new Row.Builder().setVerticalAlignment(VERTICAL_ALIGN_CENTER);
        long expiry = provider.nextExpiryAt() - now;
        if (provider.savedResets() > 0 && (provider.nextExpiryAt() == 0 || expiry > 0)) {
            for (int i = 0; i < Math.min(3, provider.savedResets()); i++) {
                credits.addContent(pill(2, 8, R.color.credit)).addContent(space(2, 0));
            }
            if (expiry > 0) {
                // As on the desktop: whole days, then hours (amber) in the last day, then minutes.
                long span = expiry >= 86_400 ? 86_400 : expiry >= 3_600 ? 3_600 : 60;
                int count = (int) Math.min(99, Math.max(1, (expiry + span - 1) / span));
                int unit = span == 86_400 ? dev.turzx.usage.wear.R.string.watch_crd_days : span == 3_600 ? dev.turzx.usage.wear.R.string.watch_hours
                        : R.string.minutes_short;
                credits.addContent(text(context.getString(unit, count), 10,
                        expiry <= 86_400 ? R.color.agent_waiting : R.color.credit, false, true, 1));
            }
        }
        // A fixed height keeps rows without credits the same pitch as rows with them.
        content.addContent(new Row.Builder().setWidth(dp(rowWidth)).setHeight(dp(CREDIT_LINE))
                .setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(new Box.Builder().setWidth(dp(LOGO_COLUMN)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(credits.build()).build())
                .addContent(quotaBar(first, color, cell)).addContent(space(CELL_GAP, 0))
                .addContent(quotaBar(weekly, color, cell)).build());
    }

    /** "48%" at the start and the reset time at the end, on one baseline, ending where the bar ends. */
    private Box figures(Quota quota, int cell) {
        var line = new Box.Builder().setWidth(dp(cell)).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                .addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(text(quota == null ? "—"
                                : context.getString(dev.turzx.usage.wear.R.string.watch_percent, quota.shownPercent()),
                                21, R.color.text_primary, true, false, 1)).build());
        if (quota != null) {
            // Lift the smaller text by the difference in descent so the baselines meet.
            line.addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_END)
                    .addContent(new Column.Builder().setHorizontalAlignment(HORIZONTAL_ALIGN_END)
                            .addContent(text(WatchText.reset(context, quota, now), 11, R.color.text_secondary,
                                    false, true, 1))
                            .addContent(space(0, BASELINE_LIFT)).build())
                    .build());
        }
        return line.build();
    }

    private Box quotaBar(Quota quota, int color, int cell) {
        return quota == null ? bar(cell, 6, 0, color, -1)
                : bar(cell, 6, quota.usedPercent(), color, quota.pacePercent());
    }

    private void addAgents(Column.Builder content, WatchStore.Reading reading) {
        var snapshot = reading.snapshot();
        if (snapshot.agentObservedAt == 0 || snapshot.agentCount == 0) {
            int message = snapshot.agentObservedAt == 0 ? dev.turzx.usage.wear.R.string.watch_agents_unavailable : dev.turzx.usage.wear.R.string.watch_no_agents;
            content.addContent(text(context.getString(dev.turzx.usage.wear.R.string.agents_heading), 15, R.color.text_primary,
                    true, false, 1));
            content.addContent(space(0, 6));
            content.addContent(text(context.getString(message), 15, R.color.text_secondary, false, false, 2));
            content.addContent(space(0, 6));
            content.addContent(text(WatchText.status(context, reading), 12, R.color.text_secondary, false, false, 1));
            return;
        }
        boolean stale = reading.stale() || snapshot.agentsStale;
        content.addContent(stale
                ? text(context.getString(dev.turzx.usage.wear.R.string.watch_agent_cached_title), 13, R.color.text_secondary, false, false, 1)
                : counts(snapshot.agentCounts));
        content.addContent(space(0, 10));
        var sessions = new ArrayList<>(snapshot.agents);
        sessions.sort(Comparator.comparing(Agent::state));
        int shown = Math.min(width >= 210 ? 3 : 2, sessions.size());
        long observedAt = Math.min(now, snapshot.agentObservedAt);
        for (int i = 0; i < shown; i++) {
            if (i > 0) {
                content.addContent(space(0, AGENT_ROW_GAP));
            }
            content.addContent(agentRow(sessions.get(i), stale, observedAt));
        }
        int hidden = snapshot.agentCount - shown;
        String status = hidden > 0 ? context.getString(dev.turzx.usage.wear.R.string.watch_agent_overflow, hidden)
                : WatchText.status(context, reading);
        content.addContent(space(0, 10));
        content.addContent(text(status, 12, hidden > 0 ? R.color.text_primary : R.color.text_secondary,
                hidden > 0, false, 1));
    }

    /** "● 2 working  ● 1 waiting": a coloured dot and count per state that has any sessions. */
    private LayoutElement counts(UsageSnapshot.AgentCounts counts) {
        var row = new Row.Builder().setVerticalAlignment(VERTICAL_ALIGN_CENTER);
        int[][] states = {
                {counts.working(), R.color.agent_working, dev.turzx.usage.wear.R.string.watch_count_working},
                {counts.waiting(), R.color.agent_waiting, dev.turzx.usage.wear.R.string.watch_count_waiting},
                {counts.idle(), R.color.agent_idle, dev.turzx.usage.wear.R.string.watch_count_idle}};
        int added = 0;
        for (int[] state : states) {
            // Idle is only spelled out when nothing else is going on; the grey badges already show it.
            if (state[0] == 0 || (state[2] == dev.turzx.usage.wear.R.string.watch_count_idle && added > 0)) {
                continue;
            }
            if (added++ > 0) {
                row.addContent(space(12, 0));
            }
            row.addContent(pill(7, 7, state[1])).addContent(space(5, 0))
                    .addContent(text(context.getString(state[2], state[0]), 13, R.color.text_secondary, false, false, 1));
        }
        // Sessions in no known state leave nothing to count; keep the header line anyway.
        return added > 0 ? row.build()
                : text(context.getString(dev.turzx.usage.wear.R.string.agents_heading), 13, R.color.text_secondary, false, false, 1);
    }

    /** Logo with a state badge, then the topic over elapsed time and model (in vendor ink). */
    private Row agentRow(Agent agent, boolean stale, long observedAt) {
        int textWidth = agentWidth - BADGE - 8;
        var detail = new Row.Builder().setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                .addContent(text(WatchText.elapsed(context, agent, observedAt), 13, R.color.text_primary,
                        false, true, 1))
                .addContent(space(6, 0))
                .addContent(new Text.Builder().setText(WatchText.model(context, agent))
                        .setFontStyle(new FontStyle.Builder().setSize(sp(13))
                                .setColor(argb(WatchText.vendorInk(context, agent.toolLabel()))).build())
                        .setMaxLines(1).setOverflow(TEXT_OVERFLOW_ELLIPSIZE).build());
        var description = new Column.Builder().setWidth(dp(textWidth)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                .addContent(text(WatchText.topic(context, agent), 16, R.color.text_primary, true, false, 1,
                        TEXT_ALIGN_START))
                .addContent(space(0, 1))
                .addContent(detail.build());
        int color = stale ? R.color.agent_idle : agent.state().color;
        return new Row.Builder().setWidth(dp(agentWidth)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(badge(agent.toolLabel(), color)).addContent(space(8, 0))
                .addContent(description.build()).build();
    }

    /** The tool's logo with a small state dot on its lower right, ringed in the page colour. */
    private Box badge(int tool, int color) {
        int dot = 10;
        return new Box.Builder().setWidth(dp(BADGE)).setHeight(dp(BADGE))
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_START).setVerticalAlignment(VERTICAL_ALIGN_TOP)
                        .addContent(logo(tool, 22)).build())
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_END).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                        .addContent(new Box.Builder().setWidth(dp(dot)).setHeight(dp(dot))
                                .setModifiers(new Modifiers.Builder()
                                        .setBackground(background(color, dot / 2 + 1))
                                        .setBorder(new Border.Builder().setWidth(dp(2))
                                                .setColor(argb(context.getColor(dev.turzx.usage.wear.R.color.page))).build())
                                        .build()).build()).build())
                .build();
    }

    private Box bar(int width, int height, int percent, int color, int pace) {
        var bar = new Box.Builder().setWidth(dp(width)).setHeight(dp(height))
                .setHorizontalAlignment(HORIZONTAL_ALIGN_START).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .setModifiers(new Modifiers.Builder().setBackground(background(R.color.track, height)).build());
        if (percent > 0) {
            // Exact width (a 2 dp sliver at 1%), not a full-height dot that reads as ~8%.
            bar.addContent(pill(Math.max(2, width * Math.min(100, percent) / 100), height, color));
        }
        if (pace >= 0) {
            bar.addContent(new Row.Builder().addContent(space(Math.min(width - 2, width * pace / 100), 0))
                    .addContent(pill(2, height, R.color.pace)).build());
        }
        return bar.build();
    }

    private Text text(String value, int size, int color, boolean bold, boolean mono, int lines) {
        return text(value, size, color, bold, mono, lines, TEXT_ALIGN_CENTER);
    }

    /** Ellipsized text fills its column, so row text aligns to the start to keep a shared left edge. */
    private Text text(String value, int size, int color, boolean bold, boolean mono, int lines, int align) {
        var font = new FontStyle.Builder().setSize(sp(size)).setColor(argb(context.getColor(color)))
                .setWeight(bold ? FONT_WEIGHT_BOLD : FONT_WEIGHT_NORMAL);
        if (mono) {
            font.setPreferredFontFamilies("monospace");
        }
        return new Text.Builder().setText(value).setFontStyle(font.build()).setMaxLines(lines)
                .setMultilineAlignment(align).setOverflow(TEXT_OVERFLOW_ELLIPSIZE).build();
    }

    private LayoutElement logo(int name, int size) {
        String id = name == R.string.claude ? "claude" : name == R.string.codex ? "codex"
                : name == R.string.antigravity ? "agy" : "";
        if (id.isEmpty()) {
            return space(size, size);
        }
        return new Image.Builder().setResourceId(id).setWidth(dp(size)).setHeight(dp(size))
                .setModifiers(new Modifiers.Builder().setSemantics(new Semantics.Builder()
                        .setContentDescription(context.getString(name)).build()).build()).build();
    }

    private Box pill(int width, int height, int color) {
        return new Box.Builder().setWidth(dp(width)).setHeight(dp(height))
                .setModifiers(new Modifiers.Builder().setBackground(background(color, Math.min(width, height) / 2 + 1))
                        .build()).build();
    }

    private Background background(int color, int radius) {
        return new Background.Builder().setColor(argb(context.getColor(color)))
                .setCorner(new Corner.Builder().setRadius(dp(radius)).build()).build();
    }

    private static Spacer space(float width, float height) {
        return new Spacer.Builder().setWidth(dp(width)).setHeight(dp(height)).build();
    }
}
