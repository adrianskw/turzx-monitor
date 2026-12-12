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

import androidx.wear.protolayout.ActionBuilders.AndroidActivity;
import androidx.wear.protolayout.ActionBuilders.AndroidBooleanExtra;
import androidx.wear.protolayout.ActionBuilders.AndroidIntExtra;
import androidx.wear.protolayout.ActionBuilders.AndroidLongExtra;
import androidx.wear.protolayout.ActionBuilders.AndroidStringExtra;
import androidx.wear.protolayout.ActionBuilders.LaunchAction;
import androidx.wear.protolayout.ActionBuilders.LoadAction;
import androidx.wear.protolayout.DimensionBuilders.DpProp;
import androidx.wear.protolayout.LayoutElementBuilders.Box;
import androidx.wear.protolayout.LayoutElementBuilders.ColorFilter;
import androidx.wear.protolayout.LayoutElementBuilders.Column;
import androidx.wear.protolayout.LayoutElementBuilders.FontStyle;
import androidx.wear.protolayout.LayoutElementBuilders.Image;
import androidx.wear.protolayout.LayoutElementBuilders.LayoutElement;
import androidx.wear.protolayout.LayoutElementBuilders.Row;
import androidx.wear.protolayout.LayoutElementBuilders.SpanText;
import androidx.wear.protolayout.LayoutElementBuilders.Spannable;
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
    private static final int CELL_GAP = 8;
    private static final int CELL_WIDTH = 78;
    private static final int ROW_WIDTH = LOGO_COLUMN + 2 * CELL_WIDTH + CELL_GAP;
    private static final int HEADER_HEIGHT = 17;
    private static final int HEADER_GAP = 4;
    private static final int HEADER_SP = 14;
    /** The orchestrator fork: the 13 sp model text's cap height, lifted by its descent. */
    private static final float FORK_HEIGHT = 9.2f;
    private static final float FORK_LIFT = 3.4f;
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
    // 12 sp, so "59m" in the last hour fits under the logo; at 13 sp it ellipsized to "59…". The
    // tile font isn't monospace, and "m" is wider than the "d" or "h" of "99d" and "23h".
    private static final int SAVED_RESET_SP = 12;
    private static final int LOGO = 22;
    private static final int COUNT = 14;
    private static final int COUNT_RING = 2;
    private static final int COUNT_SP = 10;
    private static final int BAR_HEIGHT = 8;
    // The expiry's line box (13 sp) is taller than the 12 dp bar line, which clipped its digits, so
    // it sits at the bottom of the logo column, which spans both lines. Its digits ride high there,
    // so the provider block runs this much into the gap below it to centre them on the bars.
    private static final float EXPIRY_DROP = 1.5f;
    private static final float USAGE_ROW = ROW_HEIGHT + EXPIRY_DROP;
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
     * Each provider is two lines: the logo level with the percentages, then the next saved-reset
     * expiry (Claude and Codex; Antigravity has none) level with the bars. Reset times end flush with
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
        boolean argonOnly = providers.stream().allMatch(p -> p.shortWindow() == null && p.argon() != null);
        // Column labels once, instead of on every row.
        addHeader(content, headerRow(LOGO_COLUMN)
                .addContent(cellLabel(argonOnly ? R.string.argon : R.string.short_window))
                .addContent(space(CELL_GAP, 0))
                .addContent(cellLabel(R.string.weekly_window)).build());
        for (int i = 0; i < providers.size(); i++) {
            if (i > 0) {
                content.addContent(space(0, ROW_GAP - EXPIRY_DROP));
            }
            addUsageRows(content, providers.get(i), reading.stale(), argonOnly);
        }
        String status = providers.stream().anyMatch(Provider::stale) && !reading.stale()
                ? context.getString(dev.turzx.usage.wear.R.string.watch_quota_stale) : WatchText.status(context, reading);
        // With every row full, the overhang comes out of the gap above the status line instead.
        float excess = reserveFooterSpace(content, providers.size(), EXPIRY_DROP);
        addStatus(content, status, STATUS_GAP - excess);
    }

    private Box cellLabel(int label) {
        return new Box.Builder().setWidth(scaledDp(CELL_WIDTH)).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                .addContent(text(context.getString(label), HEADER_SP, R.color.text_secondary, false, false, 1)).build();
    }

    private void addUsageRows(Column.Builder content, Provider provider, boolean cached, boolean argonOnly) {
        // Grey bars for a provider the desktop couldn't read, or a reading the phone couldn't refresh.
        int color = provider.stale() || cached ? R.color.agent_idle : provider.color();
        Quota first = provider.shortWindow();
        Quota weekly = provider.weeklyWindow();
        if (first == null && provider.argon() != null) {
            if (argonOnly) {
                first = provider.argon();
            } else if (weekly == null) {
                weekly = provider.argon();
            }
        }
        // Saved resets (Claude and Codex) show as a count on the logo, with the next expiry centred
        // under the logo and its count, level with the bars, as on the phone (ResetCredits). That
        // slot is as wide as the badge (LOGO_COLUMN - 1), and "59m" there clears the bar by 3 dp.
        boolean credits = ResetCredits.shown(provider, now);
        // The logo column spans both lines as two layers, the logo level with the percentages and
        // the expiry at the bottom, so the expiry isn't clipped to the bar line's 12 dp.
        var logoColumn = new Box.Builder().setWidth(scaledDp(LOGO_COLUMN)).setHeight(scaledDp(USAGE_ROW))
                .setHorizontalAlignment(HORIZONTAL_ALIGN_START).setVerticalAlignment(VERTICAL_ALIGN_TOP)
                .addContent(new Box.Builder().setHeight(scaledDp(FIGURE_LINE)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                        .addContent(credits ? creditBadge(provider) : logo(provider.name(), LOGO)).build());
        String expiry = credits ? ResetCredits.expiry(context, provider, now) : null;
        if (expiry != null) {
            logoColumn.addContent(new Box.Builder().setWidth(scaledDp(LOGO_COLUMN - 1)).setHeight(expand())
                    .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                    .addContent(text(expiry, SAVED_RESET_SP,
                            ResetCredits.soon(provider, now) ? R.color.agent_waiting : R.color.credit, false, true, 1))
                    .build());
        }
        var grid = new Column.Builder()
                .addContent(new Row.Builder().setHeight(scaledDp(FIGURE_LINE)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                        .addContent(figures(first)).addContent(space(CELL_GAP, 0)).addContent(figures(weekly)).build())
                .addContent(new Row.Builder().setHeight(scaledDp(CREDIT_LINE)).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                        .addContent(quotaBar(first, color)).addContent(space(CELL_GAP, 0))
                        .addContent(quotaBar(weekly, color)).build());
        content.addContent(new Row.Builder().setWidth(scaledDp(ROW_WIDTH)).setHeight(scaledDp(USAGE_ROW))
                .setVerticalAlignment(VERTICAL_ALIGN_TOP)
                .addContent(logoColumn.build()).addContent(grid.build()).build());
    }

    private Box quotaBar(Quota quota, int color) {
        return quota == null ? bar(CELL_WIDTH, BAR_HEIGHT, 0, color, -1)
                : bar(CELL_WIDTH, BAR_HEIGHT, quota.usedPercent(), color, quota.pacePercent());
    }

    /** The logo with the saved-reset count on its upper right, ringed in the page colour. */
    private Box creditBadge(Provider provider) {
        var count = new Box.Builder().setWidth(scaledDp(COUNT)).setHeight(scaledDp(COUNT))
                .setHorizontalAlignment(HORIZONTAL_ALIGN_CENTER).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                .setModifiers(new Modifiers.Builder().setBackground(background(R.color.credit, COUNT / 2 + 1))
                        .setBorder(new Border.Builder().setWidth(scaledDp(COUNT_RING))
                                .setColor(argb(context.getColor(dev.turzx.usage.wear.R.color.page))).build())
                        .build())
                .addContent(text(ResetCredits.count(provider), COUNT_SP, dev.turzx.usage.wear.R.color.page,
                        true, false, 1));
        return new Box.Builder().setWidth(scaledDp(LOGO_COLUMN - 1)).setHeight(scaledDp(FIGURE_LINE))
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_START).setVerticalAlignment(VERTICAL_ALIGN_CENTER)
                        .addContent(logo(provider.name(), LOGO)).build())
                .addContent(new Box.Builder().setWidth(expand()).setHeight(expand())
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_END).setVerticalAlignment(VERTICAL_ALIGN_TOP)
                        .setModifiers(new Modifiers.Builder().setSemantics(new Semantics.Builder()
                                .setContentDescription(ResetCredits.describe(context, provider, now)).build()).build())
                        .addContent(count.build()).build())
                .build();
    }

    /** "48%" at the start and the reset time at the end, flush with the bar's right edge. */
    private Box figures(Quota quota) {
        int percentColor = quota == null ? R.color.text_primary : quota.percentTextColor();
        var line = new Box.Builder().setWidth(scaledDp(CELL_WIDTH)).setVerticalAlignment(VERTICAL_ALIGN_BOTTOM)
                .addContent(new Box.Builder().setWidth(expand()).setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .addContent(text(quota == null ? "—"
                                : context.getString(dev.turzx.usage.wear.R.string.watch_percent, quota.shownPercent()),
                                FIGURE_SP, percentColor, true, false, 1)).build());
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
            content.addContent(agentRow(sessions.get(i), i, stale, elapsedAt));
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
        reserveFooterSpace(content, visibleRows, 0);
    }

    /**
     * {@code overhang}: how far the last row runs past the row grid. Returns how far the rows run
     * past the body.
     */
    private float reserveFooterSpace(Column.Builder content, int visibleRows, float overhang) {
        float usedHeight = visibleRows == 0 ? 0 : visibleRows * ROW_HEIGHT + (visibleRows - 1) * ROW_GAP + overhang;
        if (usedHeight < BODY_HEIGHT) {
            content.addContent(space(0, BODY_HEIGHT - usedHeight));
        }
        return Math.max(0, usedHeight - BODY_HEIGHT);
    }

    private void addStatus(Column.Builder content, String status) {
        addStatus(content, status, STATUS_GAP);
    }

    private void addStatus(Column.Builder content, String status, float gap) {
        content.addContent(space(0, gap));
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
    private Row agentRow(Agent agent, int index, boolean stale, long observedAt) {
        int textWidth = ROW_WIDTH - LOGO_COLUMN;
        int ink = WatchText.vendorInk(context, agent.toolLabel());
        LayoutElement model = new Text.Builder().setText(WatchText.model(context, agent))
                .setFontStyle(new FontStyle.Builder().setSize(sp(13 * scale)).setColor(argb(ink)).build())
                .setMaxLines(1).setMultilineAlignment(TEXT_ALIGN_START)
                .setOverflow(TEXT_OVERFLOW_ELLIPSIZE).build();
        boolean fork = agent.orchestrator() && !agent.model().isEmpty();
        String effort = agent.model().isEmpty() ? "" : agent.effort();
        if (fork || !effort.isEmpty()) {
            // "4 Neon", the fork on the text's baseline and as tall as its capitals, " · high"
            var line = new Row.Builder().setVerticalAlignment(VERTICAL_ALIGN_BOTTOM).addContent(model);
            if (fork) {
                line.addContent(space(3, 0))
                        .addContent(new Box.Builder().setHeight(scaledDp(FORK_HEIGHT + FORK_LIFT))
                                .setVerticalAlignment(VERTICAL_ALIGN_TOP)
                                .addContent(new Image.Builder().setResourceId(TurzxTile.FORK)
                                        .setWidth(scaledDp(FORK_HEIGHT * 750f / 876f)).setHeight(scaledDp(FORK_HEIGHT))
                                        .setColorFilter(new ColorFilter.Builder().setTint(argb(ink)).build())
                                        .build())
                                .build());
            }
            if (!effort.isEmpty()) {
                line.addContent(effortTail(agent.effortTail(context, 1f, false).toString(), 13, ink));
            }
            model = line.build();
        }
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
        var row = new Row.Builder().setWidth(scaledDp(ROW_WIDTH)).setHeight(scaledDp(ROW_HEIGHT))
                .setVerticalAlignment(VERTICAL_ALIGN_TOP)
                .addContent(new Box.Builder().setWidth(scaledDp(LOGO_COLUMN)).setHeight(scaledDp(FIGURE_LINE))
                        .setHorizontalAlignment(HORIZONTAL_ALIGN_START)
                        .setVerticalAlignment(VERTICAL_ALIGN_CENTER).addContent(badge(agent.toolLabel(), color)).build())
                .addContent(description.build());
        if (agent.phoneUrl() != null) {
            row.setModifiers(new Modifiers.Builder()
                    .setClickable(openAgentClick(agent, index, stale, observedAt))
                    .setSemantics(new Semantics.Builder()
                            .setContentDescription(context.getString(
                                    dev.turzx.usage.wear.R.string.watch_agent_row_open_description,
                                    context.getString(agent.toolLabel()),
                                    WatchText.topic(context, agent)))
                            .build())
                    .build());
        }
        return row.build();
    }

    private Clickable openAgentClick(Agent agent, int index, boolean stale, long observedAt) {
        var activity = new AndroidActivity.Builder()
                .setPackageName(context.getPackageName())
                .setClassName(AgentActionActivity.class.getName())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_TOOL,
                        new AndroidStringExtra.Builder()
                                .setValue(AgentActionActivity.toolName(agent.toolLabel())).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_TOPIC,
                        new AndroidStringExtra.Builder().setValue(agent.topic()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_STATE,
                        new AndroidStringExtra.Builder().setValue(agent.state().name()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_SINCE,
                        new AndroidLongExtra.Builder().setValue(agent.since()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_OBSERVED_AT,
                        new AndroidLongExtra.Builder().setValue(observedAt).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_STALE,
                        new AndroidBooleanExtra.Builder().setValue(stale).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_MODEL,
                        new AndroidStringExtra.Builder().setValue(agent.model()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_EFFORT,
                        new AndroidStringExtra.Builder().setValue(agent.effort()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_ORCHESTRATOR,
                        new AndroidBooleanExtra.Builder().setValue(agent.orchestrator()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_CONTEXT_PERCENT,
                        new AndroidIntExtra.Builder().setValue(agent.contextPercent()).build())
                .addKeyToExtraMapping(AgentActionActivity.EXTRA_REMOTE_ID,
                        new AndroidStringExtra.Builder().setValue(agent.remoteId()).build())
                .build();
        return new Clickable.Builder()
                .setId("agent_" + index)
                .setOnClick(new LaunchAction.Builder().setAndroidActivity(activity).build())
                .build();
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

    /** " • high" with the bullet set smaller, as the phone and desktop draw it. */
    private LayoutElement effortTail(String tail, float size, int color) {
        int dot = tail.indexOf('•');
        if (dot < 0 || dot + 1 >= tail.length()) {
            return text(tail, Math.round(size), color, false, false, 1);
        }
        FontStyle plain = new FontStyle.Builder().setSize(sp(size * scale)).setColor(argb(color)).build();
        FontStyle dotStyle = new FontStyle.Builder().setSize(sp(size * UsageSnapshot.Agent.WATCH_DOT_SCALE * scale))
                .setColor(argb(color)).build();
        return new Spannable.Builder().setMaxLines(1)
                .addSpan(new SpanText.Builder().setText(tail.substring(0, dot)).setFontStyle(plain).build())
                .addSpan(new SpanText.Builder().setText(tail.substring(dot, dot + 1)).setFontStyle(dotStyle).build())
                .addSpan(new SpanText.Builder().setText(tail.substring(dot + 1)).setFontStyle(plain).build())
                .build();
    }

    private Spacer space(float width, float height) {
        return new Spacer.Builder().setWidth(scaledDp(width)).setHeight(scaledDp(height)).build();
    }
}
