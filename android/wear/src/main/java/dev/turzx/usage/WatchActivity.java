package dev.turzx.usage;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.Comparator;

import dev.turzx.usage.common.R;

/** Every agent session, behind the Agents tile; the Usage tile already shows everything. */
public final class WatchActivity extends Activity {
    static final String AGENTS = "agents";
    private SharedPreferences cache;
    private String shown = "";
    private ScrollView scroll;
    private LinearLayout content;
    private final Runnable redraw = this::render;
    private final SharedPreferences.OnSharedPreferenceChangeListener onSnapshot =
            (store, key) -> {
                content.removeCallbacks(redraw);
                content.post(redraw);
            };

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        cache = getSharedPreferences(WatchStore.PREFS, MODE_PRIVATE);
        scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setVerticalScrollBarEnabled(true);
        scroll.setFocusable(true);
        scroll.setFocusableInTouchMode(true);
        content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(dp(16), dp(30), dp(16), dp(52));
        scroll.addView(content);
        setContentView(scroll);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        scroll.scrollTo(0, 0);
    }

    @Override
    protected void onStart() {
        super.onStart();
        cache.registerOnSharedPreferenceChangeListener(onSnapshot);
        render();
        var reading = WatchStore.read(this);
        EventLog.log(this, "watch", "agents.open", "age_ms", EventLog.age(reading.fetchedAt()),
                "stale", reading.stale());
        scroll.requestFocus(); // The crown scrolls the focused view.
        WatchStore.requestRefresh(this, false);
    }

    @Override
    protected void onStop() {
        cache.unregisterOnSharedPreferenceChangeListener(onSnapshot);
        content.removeCallbacks(redraw);
        super.onStop();
    }

    /**
     * Rebuilds the list only when the reading or its "min. ago" text changed, and keeps the scroll
     * position, so a sync arriving while the list is open does not jump it back to the top.
     */
    private void render() {
        var reading = WatchStore.read(this);
        String key = cache.getAll() + "@" + System.currentTimeMillis() / RefreshCadence.MINUTE_MILLIS;
        if (key.equals(shown)) {
            return;
        }
        shown = key;
        int scrolled = scroll.getScrollY();
        content.removeAllViews();
        var heading = label(getString(dev.turzx.usage.wear.R.string.agents_heading), 20, getColor(R.color.text_primary), true);
        heading.setGravity(Gravity.CENTER);
        heading.setAccessibilityHeading(true);
        content.addView(heading);
        if (reading.snapshot() == null) {
            var hint = label(WatchText.setup(this, reading), 16, getColor(R.color.text_secondary), false);
            hint.setGravity(Gravity.CENTER);
            hint.setPadding(0, dp(10), 0, dp(10));
            content.addView(hint);
            return;
        }

        String summary = WatchText.status(this, reading);
        var snapshot = reading.snapshot();
        if (snapshot.agentCount > 0 && !(reading.stale() || snapshot.agentsStale)) {
            summary = getString(dev.turzx.usage.wear.R.string.watch_agent_meta, getString(dev.turzx.usage.wear.R.string.watch_agent_summary,
                    snapshot.agentCounts.working(), snapshot.agentCounts.waiting()), summary);
        }
        var status = label(summary, 13, getColor(R.color.text_secondary), false);
        status.setGravity(Gravity.CENTER);
        status.setPadding(0, 0, 0, dp(6));
        content.addView(status);
        showAgents(reading);
        scroll.post(() -> scroll.scrollTo(0, scrolled));
    }

    private void showAgents(WatchStore.Reading reading) {
        var snapshot = reading.snapshot();
        if (snapshot.agentObservedAt == 0 || snapshot.agentCount == 0) {
            centerMessage(snapshot.agentObservedAt == 0 ? dev.turzx.usage.wear.R.string.watch_agents_unavailable : dev.turzx.usage.wear.R.string.watch_no_agents);
            return;
        }
        var sessions = new ArrayList<>(snapshot.agents);
        sessions.sort(Comparator.comparing(UsageSnapshot.Agent::state));
        long nowSec = System.currentTimeMillis() / 1000;
        long observedAt = Math.min(nowSec, snapshot.agentObservedAt);
        boolean stale = reading.stale() || snapshot.agentsStale;
        long elapsedAt = stale ? observedAt : nowSec;
        for (var agent : sessions) {
            var card = card();
            int vendor = getColor(WatchText.vendorColor(agent.toolLabel()));

            var title = row();
            title.setGravity(Gravity.CENTER_VERTICAL);
            title.addView(logo(agent.toolLabel(), 20));
            var topic = label(WatchText.topic(this, agent), 17, getColor(R.color.text_primary), true);
            topic.setMaxLines(2);
            topic.setEllipsize(TextUtils.TruncateAt.END);
            topic.setPadding(dp(8), 0, dp(6), 0);
            title.addView(topic, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));
            var dot = new View(this);
            dot.setBackground(rounded(stale ? R.color.agent_idle : agent.state().color, 6));
            title.addView(dot, new LinearLayout.LayoutParams(dp(11), dp(11)));
            card.addView(title);

            // State and time share a line with the context bar; the model gets the full width below.
            var detail = row();
            detail.setGravity(Gravity.CENTER_VERTICAL);
            detail.setPadding(dp(28), dp(3), 0, 0);
            int state = stale ? dev.turzx.usage.wear.R.string.watch_agent_cached_title : agent.state().label;
            var stateText = label(getString(dev.turzx.usage.wear.R.string.watch_agent_meta, getString(state),
                    WatchText.elapsed(this, agent, elapsedAt)), 14,
                    getColor(stale ? R.color.agent_idle : agent.state().color), false);
            stateText.setSingleLine(true);
            stateText.setEllipsize(TextUtils.TruncateAt.END);
            detail.addView(stateText, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));
            if (agent.contextPercent() >= 0) {
                int fill = agent.contextPercent() >= 85 ? getColor(R.color.agent_waiting) : vendor;
                var bar = new Bar(this, agent.contextPercent(), fill);
                bar.setContentDescription(getString(dev.turzx.usage.wear.R.string.watch_context_description, agent.contextPercent()));
                var lp = new LinearLayout.LayoutParams(dp(36), dp(6));
                lp.leftMargin = dp(8);
                detail.addView(bar, lp);
            }
            card.addView(detail);

            int ink = WatchText.vendorInk(this, agent.toolLabel());
            var model = label(WatchText.model(this, agent), 14, ink, false);
            if (!agent.model().isEmpty()) {
                // "4 Neon", the orchestrator fork, then " · high"
                var line = new android.text.SpannableStringBuilder(model.getText());
                if (agent.orchestrator()) {
                    line.append(fork(model, ink));
                }
                model.setText(line.append(agent.effortTail(this, UsageSnapshot.Agent.WATCH_DOT_SCALE, false)));
                model.setContentDescription(agent.modelDescription(this));
            }
            model.setSingleLine(true);
            model.setEllipsize(TextUtils.TruncateAt.END);
            model.setPadding(dp(28), dp(2), 0, 0);
            card.addView(model);
        }
    }

    private void centerMessage(int text) {
        var message = label(getString(text), 16, getColor(R.color.text_secondary), false);
        message.setGravity(Gravity.CENTER);
        message.setPadding(0, dp(10), 0, 0);
        content.addView(message);
    }

    private LinearLayout card() {
        var card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setPadding(dp(12), dp(10), dp(12), dp(11));
        card.setBackground(rounded(R.color.card, 14));
        var lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(6);
        content.addView(card, lp);
        return card;
    }

    private LinearLayout row() {
        var row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        return row;
    }

    private View logo(int name, int size) {
        int resource = name == R.string.claude ? R.drawable.logo_claude : name == R.string.codex
                ? R.drawable.logo_codex : name == R.string.antigravity ? R.drawable.logo_agy : 0;
        var frame = new FrameLayout(this);
        frame.setLayoutParams(new LinearLayout.LayoutParams(dp(size), dp(size)));
        if (resource != 0) {
            var image = new ImageView(this);
            image.setImageResource(resource);
            image.setContentDescription(getString(name));
            frame.addView(image, new FrameLayout.LayoutParams(dp(size), dp(size)));
        }
        return frame;
    }

    private GradientDrawable rounded(int color, int radius) {
        var background = new GradientDrawable();
        background.setColor(getColor(color));
        background.setCornerRadius(dp(radius));
        return background;
    }

    /** The orchestrator fork for after the label's text, as tall as its capitals. */
    private CharSequence fork(TextView label, int color) {
        var fork = getDrawable(R.drawable.ic_fork).mutate();
        fork.setTint(color);
        var caps = new android.graphics.Rect();
        label.getPaint().getTextBounds("H", 0, 1, caps);
        int height = caps.height();
        fork.setBounds(0, 0, Math.round(height * 750f / 876f), height);
        var text = new android.text.SpannableString("\u2005\uFFFC");
        text.setSpan(new android.text.style.ImageSpan(fork, android.text.style.DynamicDrawableSpan.ALIGN_BASELINE),
                1, 2, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return text;
    }

    private TextView label(String value, int size, int color, boolean bold) {
        var view = new TextView(this);
        view.setText(value);
        view.setTextSize(size);
        view.setTextColor(color);
        view.setTypeface(Typeface.DEFAULT, bold ? Typeface.BOLD : Typeface.NORMAL);
        return view;
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    /** A rounded context bar. */
    private static final class Bar extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rect = new RectF();
        private final int percent;
        private final int color;

        Bar(Context context, int percent, int color) {
            super(context);
            this.percent = percent;
            this.color = color;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            float radius = getHeight() / 2f;
            paint.setColor(getContext().getColor(R.color.track));
            rect.set(0, 0, getWidth(), getHeight());
            canvas.drawRoundRect(rect, radius, radius, paint);
            if (percent > 0) {
                paint.setColor(color);
                rect.set(0, 0, Math.max(getHeight(), getWidth() * Math.min(100, percent) / 100f), getHeight());
                canvas.drawRoundRect(rect, radius, radius, paint);
            }
        }
    }
}
