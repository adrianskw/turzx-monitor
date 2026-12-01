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
import androidx.wear.protolayout.DimensionBuilders.DpProp;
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
 * Shared row grid for the round tiles, centred between the system icon areas.
 */
final class WatchTileLayout {
    static final String REFRESH = "refresh";
    private static final int REFERENCE_SIZE = 240;
    // The measured face icons end at about 16 dp and the activity chip starts at 197 dp.
    private static final int TOP_CLEARANCE = 28;
    private static final int BOTTOM_CLEARANCE = 50;
    private static final int LOGO_COLUMN = 27;
    private static final int CREDIT_GAP = 6;
    private static final int CELL_GAP = 8;
    private static final int CELL_WIDTH = 78;
    private static final int ROW_WIDTH = LOGO_COLUMN + 2 * CELL_WIDTH + CELL_GAP;
    private static final int CREDIT_REACH = 13;
    private static final int HEADER_HEIGHT = 17;
    private static final int HEADER_GAP = 4;
    private static final int HEADER_SP = 14;
    private static final int FIGURE_LINE = 24;
    private static final int CREDIT_LINE = 12;
    private static final int ROW_HEIGHT = FIGURE_LINE + CREDIT_LINE;
    private static final int ROW_GAP = 6;
    private static final int GRID_ROWS = 3;
    private static final int BODY_HEIGHT = GRID_ROWS * ROW_HEIGHT + (GRID_ROWS - 1) * ROW_GAP;
    private static final int STATUS_GAP = 4;
    private static final int STATUS_HEIGHT = 16;
    private static final int FIGURE_SP = 19;
    private static final int RESET_LIFT = 4;
    private static final int SAVED_RESET_SP = 12;
    private static final int BAR_HEIGHT = 8;
    private static final int BADGE = 24;
    private final Context context;
    private final int maxAgentRows;
    private final float scale;
    private final long now = System.currentTimeMillis() / 1000;

    WatchTileLayout(Context context, int screenWidth, int screenHeight) {
        this.context = context;
        int width = screenWidth > 0 ? screenWidth : 192;
        int height = screenHeight > 0 ? screenHeight : width;
        scale = Math.min(REFERENCE_SIZE, Math.min(width, height)) / (float) REFERENCE_SIZE;
        maxAgentRows = Math.min(width, height) >= 210 ? 3 : 2;
    }

    LayoutElement render(WatchStore.Reading reading, boolean agents) {
        var content = new Column.Builder().setWidth(scaledDp(ROW_WIDTH)).setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER);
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
        var frame = new Column.Builder().setWidth(expand()).setHeight(expand())
                .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER)
                .addContent(space(0, TOP_CLEARANCE))
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER)
                        .setVerticalAlignment(VERTICAL_ALIGN_CENTER).addContent(content.build()).build())
                .addContent(space(0, BOTTOM_CLEARANCE));
        return new Box.Builder().setWidth(expand()).setHeight(expand())
                .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .setModifiers(new Modifiers.Builder().setBackground(background(dev.turzx.usage.wear.R.color.page, 0)).setClickable(click)
                        .build())
                .addContent(frame.build()).build();
    }

    /**
     * Each provider is two lines: the logo level with the percentages, then the saved-reset credits
     * (Claude and Codex; Antigravity has none) level with the bars. Reset times end flush with
     * their bar and sit slightly higher to leave a clearer gap.
     * Shorter bar lines make room for distinct gaps between providers and above the footer.
     */
    private void addUsage(Column.Builder content, WatchStore.Reading reading) {
        var providers = reading.snapshot().providers;
        if (providers.isEmpty()) {
            addEmptyState(content, reading, dev.turzx.usage.wear.R.string.usage_heading,
                    dev.turzx.usage.wear.R.string.watch_no_usage);
            return;
        }
        // Wider than the rows so a credit line can reach left; every row stays centred.
        content.setWidth(scaledDp(ROW_WIDTH + 2 * CREDIT_REACH));
        boolean argonOnly = providers.stream().allMatch(p -> p.shortWindow() == null && p.argon() != null);
        // Column labels once, instead of on every row.
        addHeader(content, headerRow(LOGO_COLUMN)
                .addContent(cellLabel(argonOnly ? R.string.argon : R.string.short_window))
                .addContent(space(CELL_GAP, 0))
                .addContent(cellLabel(R.string.weekly_window)).build());
        for (int i = 0; i < providers.size(); i++) {
            if (i > 0) {
                content.addContent(space(0, ROW_GAP));
            }
            addUsageRows(content, providers.get(i), reading.stale());
        }
        String status = providers.stream().anyMatch(Provider::stale) && !reading.stale()
                ? context.getString(dev.turzx.usage.wear.R.string.watch_quota_stale) : WatchText.status(context, reading);
        reserveFooterSpace(content, providers.size());
        addStatus(content, status);
    }

    private Box cellLabel(int label) {
        return new Box.Builder().setWidth(scaledDp(CELL_WIDTH)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                .addContent(text(context.getString(label), HEADER_SP, R.color.text_secondary, false, false, 1)).build();
    }

    private void addUsageRows(Column.Builder content, Provider provider, boolean cached) {
        // Grey bars for a provider the desktop couldn't read, or a reading the phone couldn't refresh.
        int color = provider.stale() || cached ? R.color.agent_idle : provider.color();
        Quota first = provider.shortWindow() == null ? provider.argon() : provider.shortWindow();
        Quota weekly = provider.weeklyWindow();
        content.addContent(new Row.Builder().setWidth(scaledDp(ROW_WIDTH)).setHeight(scaledDp(FIGURE_LINE))
                .setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(new Box.Builder().setWidth(scaledDp(LOGO_COLUMN)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(logo(provider.name(), 22)).build())
                .addContent(figures(first)).addContent(space(CELL_GAP, 0)).addContent(figures(weekly))
                .build());

        // Up to three ticks, then the expiry, right-aligned as one group so it ends just short of
        // the bar whatever the count. It reaches left into the curve (CREDIT_REACH), so the logo
        // column stays narrow and the bars long. The widest case, three ticks and "99d", keeps
        // its ink within 114 dp of the centre (scripts/tile_preview.py); the last hour reads "<1h" because "59m"
        // is 4 dp wider. The ticks and bars are about the height of a digit.
        var credits = new Row.Builder().setVerticalAlignment(VERTICAL_ALIGN_CENTER);
        long expiry = provider.nextExpiryAt() - now;
        if (provider.savedResets() > 0 && (provider.nextExpiryAt() == 0 || expiry > 0)) {
            for (int i = 0; i < Math.min(3, provider.savedResets()); i++) {
                if (i > 0) {
                    credits.addContent(space(1, 0));
                }
                credits.addContent(pill(2, 10, R.color.credit));
            }
            if (expiry > 0) {
                // Whole days, then hours (amber) in the last day, then "<1h".
                long span = expiry >= 86_400 ? 86_400 : 3_600;
                int count = (int) Math.min(99, Math.max(1, (expiry + span - 1) / span));
                String left = expiry < 3_600 ? context.getString(dev.turzx.usage.wear.R.string.watch_under_hour)
                        : context.getString(span == 86_400 ? dev.turzx.usage.wear.R.string.watch_crd_days
                                : dev.turzx.usage.wear.R.string.watch_hours, count);
                credits.addContent(space(1, 0)).addContent(text(left, SAVED_RESET_SP,
                        expiry <= 86_400 ? R.color.agent_waiting : R.color.credit, false, true, 1));
            }
        }
        // A fixed height keeps rows without credits the same pitch as rows with them.
        content.addContent(new Row.Builder().setWidth(scaledDp(ROW_WIDTH + 2 * CREDIT_REACH)).setHeight(scaledDp(CREDIT_LINE))
                .setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(new Box.Builder().setWidth(scaledDp(CREDIT_REACH + LOGO_COLUMN - CREDIT_GAP))
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_END).addContent(credits.build()).build())
                .addContent(space(CREDIT_GAP, 0))
                .addContent(quotaBar(first, color)).addContent(space(CELL_GAP, 0))
                .addContent(quotaBar(weekly, color)).addContent(space(CREDIT_REACH, 0)).build());
    }

    /** "48%" at the start and the reset time at the end, flush with the bar's right edge. */
    private Box figures(Quota quota) {
        var line = new Box.Builder().setWidth(scaledDp(CELL_WIDTH)).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                .addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(text(quota == null ? "—"
                                : context.getString(dev.turzx.usage.wear.R.string.watch_percent, quota.shownPercent()),
                                FIGURE_SP, R.color.text_primary, true, false, 1)).build());
        if (quota != null) {
            // Account for the smaller font's descent and leave a little more air above the bar.
            line.addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_END)
                    .addContent(new Column.Builder().setHorizontalAlignment(HORIZONTAL_ALIGN_END)
                            .addContent(text(WatchText.reset(context, quota, now), 11, R.color.text_secondary,
                                    false, true, 1))
                            .addContent(space(0, RESET_LIFT)).build())
                    .build());
        }
        return line.build();
    }

    private Box quotaBar(Quota quota, int color) {
        return quota == null ? bar(CELL_WIDTH, BAR_HEIGHT, 0, color, -1)
                : bar(CELL_WIDTH, BAR_HEIGHT, quota.usedPercent(), color, quota.pacePercent());
    }

    private void addAgents(Column.Builder content, WatchStore.Reading reading) {
        var snapshot = reading.snapshot();
        if (snapshot.agentObservedAt == 0 || snapshot.agentCount == 0) {
            int message = snapshot.agentObservedAt == 0 ? dev.turzx.usage.wear.R.string.watch_agents_unavailable : dev.turzx.usage.wear.R.string.watch_no_agents;
            addEmptyState(content, reading, dev.turzx.usage.wear.R.string.agents_heading, message);
            return;
        }
        boolean stale = reading.stale() || snapshot.agentsStale;
        addHeader(content, stale
                ? headerLabel(dev.turzx.usage.wear.R.string.watch_agent_cached_title)
                : counts(snapshot.agentCounts));
        var sessions = new ArrayList<>(snapshot.agents);
        sessions.sort(Comparator.comparing(Agent::state));
        int shown = Math.min(maxAgentRows, sessions.size());
        long observedAt = Math.min(now, snapshot.agentObservedAt);
        long elapsedAt = stale ? observedAt : now;
        for (int i = 0; i < shown; i++) {
            if (i > 0) {
                content.addContent(space(0, ROW_GAP));
            }
            content.addContent(agentRow(sessions.get(i), stale, elapsedAt));
        }
        int hidden = snapshot.agentCount - shown;
        String status = hidden > 0 ? context.getString(dev.turzx.usage.wear.R.string.watch_agent_overflow, hidden)
                : WatchText.status(context, reading);
        reserveFooterSpace(content, shown);
        addStatus(content, status);
    }

    private void addEmptyState(Column.Builder content, WatchStore.Reading reading, int title, int message) {
        addHeader(content, headerLabel(title));
        content.addContent(band(text(context.getString(message), 15, R.color.text_secondary, false, false, 2),
                BODY_HEIGHT));
        addStatus(content, WatchText.status(context, reading));
    }

    private Row.Builder headerRow(int inset) {
        return new Row.Builder().setWidth(scaledDp(ROW_WIDTH)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .addContent(space(inset, 0));
    }

    private Row headerLabel(int label) {
        return headerRow(LOGO_COLUMN)
                .addContent(text(context.getString(label), HEADER_SP, R.color.text_secondary, false, false, 1))
                .build();
    }

    private void addHeader(Column.Builder content, LayoutElement header) {
        content.addContent(band(header, HEADER_HEIGHT));
        content.addContent(space(0, HEADER_GAP));
    }

    private Box band(LayoutElement element, int height) {
        return new Box.Builder().setHeight(scaledDp(height)).setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER)
                .setVerticalAlignment(VERTICAL_ALIGN_CENTER).addContent(element).build();
    }

    private void reserveFooterSpace(Column.Builder content, int visibleRows) {
        int usedHeight = visibleRows == 0 ? 0 : visibleRows * ROW_HEIGHT + (visibleRows - 1) * ROW_GAP;
        if (usedHeight < BODY_HEIGHT) {
            content.addContent(space(0, BODY_HEIGHT - usedHeight));
        }
    }

    private void addStatus(Column.Builder content, String status) {
        content.addContent(space(0, STATUS_GAP));
        content.addContent(band(text(status, 13, R.color.text_secondary, false, false, 1), STATUS_HEIGHT));
    }

    /** A coloured dot and count for each displayed state, with waiting first. */
    private LayoutElement counts(UsageSnapshot.AgentCounts counts) {
        int dot = 5;
        int dotGap = 2;
        var row = headerRow(LOGO_COLUMN - dot - dotGap);
        int[][] states = {
                {counts.waiting(), R.color.agent_waiting, dev.turzx.usage.wear.R.string.watch_count_waiting},
                {counts.working(), R.color.agent_working, dev.turzx.usage.wear.R.string.watch_count_working},
                {counts.idle(), R.color.agent_idle, dev.turzx.usage.wear.R.string.watch_count_idle}};
        int added = 0;
        for (int[] state : states) {
            // Idle is only spelled out when nothing else is going on; the grey badges already show it.
            if (state[0] == 0 || (state[2] == dev.turzx.usage.wear.R.string.watch_count_idle && added > 0)) {
                continue;
            }
            if (added++ > 0) {
                row.addContent(space(8, 0));
            }
            row.addContent(pill(dot, dot, state[1])).addContent(space(dotGap, 0))
                    .addContent(text(context.getString(state[2], state[0]), HEADER_SP,
                            R.color.text_secondary, false, false, 1));
        }
        // Sessions in no known state leave nothing to count; keep the header line anyway.
        return added > 0 ? row.build() : headerLabel(dev.turzx.usage.wear.R.string.agents_heading);
    }

    /** The topic and model share a left edge, with elapsed time right-aligned like the quota resets. */
    private Row agentRow(Agent agent, boolean stale, long observedAt) {
        int textWidth = ROW_WIDTH - LOGO_COLUMN;
        var model = new Text.Builder().setText(WatchText.model(context, agent))
                .setFontStyle(new FontStyle.Builder().setSize(sp(13 * scale))
                        .setColor(argb(WatchText.vendorInk(context, agent.toolLabel()))).build())
                .setMaxLines(1).setMultilineAlignment(TEXT_ALIGN_START)
                .setOverflow(TEXT_OVERFLOW_ELLIPSIZE).build();
        var detail = new Row.Builder().setWidth(scaledDp(textWidth)).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                .addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(model).build())
                .addContent(space(6, 0))
                .addContent(text(WatchText.elapsed(context, agent, observedAt), 13, R.color.text_primary,
                        false, true, 1));
        var description = new Column.Builder().setWidth(scaledDp(textWidth)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                .addContent(space(0, 1))
                .addContent(text(WatchText.topic(context, agent), 16, R.color.text_primary, true, false, 1,
                        TEXT_ALIGN_START))
                .addContent(detail.build());
        int color = stale ? R.color.agent_idle : agent.state().color;
        return new Row.Builder().setWidth(scaledDp(ROW_WIDTH)).setHeight(scaledDp(ROW_HEIGHT))
                .setVerticalAlignment(VERTICAL_ALIGN_TOP)
                .addContent(new Box.Builder().setWidth(scaledDp(LOGO_COLUMN)).setHeight(scaledDp(FIGURE_LINE))
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .setVerticalAlignment(VERTICAL_ALIGN_CENTER).addContent(badge(agent.toolLabel(), color)).build())
                .addContent(description.build()).build();
    }

    /** The tool's logo with a small state dot on its lower right, ringed in the page colour. */
    private Box badge(int tool, int color) {
        int dot = 10;
        return new Box.Builder().setWidth(scaledDp(BADGE)).setHeight(scaledDp(BADGE))
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_START).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                        .addContent(logo(tool, 22)).build())
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_END).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                        .addContent(new Box.Builder().setWidth(scaledDp(dot)).setHeight(scaledDp(dot))
                                .setModifiers(new Modifiers.Builder()
                                        .setBackground(background(color, dot / 2 + 1))
                                        .setBorder(new Border.Builder().setWidth(scaledDp(2))
                                                .setColor(argb(context.getColor(dev.turzx.usage.wear.R.color.page))).build())
                                        .build()).build()).build())
                .build();
    }

    private Box bar(int width, int height, int percent, int color, int pace) {
        var bar = new Box.Builder().setWidth(scaledDp(width)).setHeight(scaledDp(height))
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
        var font = new FontStyle.Builder().setSize(sp(size * scale)).setColor(argb(context.getColor(color)))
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
        return new Image.Builder().setResourceId(id).setWidth(scaledDp(size)).setHeight(scaledDp(size))
                .setModifiers(new Modifiers.Builder().setSemantics(new Semantics.Builder()
                        .setContentDescription(context.getString(name)).build()).build()).build();
    }

    private Box pill(int width, int height, int color) {
        return new Box.Builder().setWidth(scaledDp(width)).setHeight(scaledDp(height))
                .setModifiers(new Modifiers.Builder().setBackground(background(color, Math.min(width, height) / 2 + 1))
                        .build()).build();
    }

    private Background background(int color, int radius) {
        return new Background.Builder().setColor(argb(context.getColor(color)))
                .setCorner(new Corner.Builder().setRadius(scaledDp(radius)).build()).build();
    }

    private DpProp scaledDp(float value) {
        return dp(value * scale);
    }

    private Spacer space(float width, float height) {
        return new Spacer.Builder().setWidth(scaledDp(width)).setHeight(scaledDp(height)).build();
    }
}
