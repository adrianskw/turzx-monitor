package dev.turzx.usage;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.wear.remote.interactions.RemoteActivityHelper;
import androidx.wear.widget.ConfirmationOverlay;

import com.google.common.util.concurrent.ListenableFuture;

import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import dev.turzx.usage.UsageSnapshot.Agent;
import dev.turzx.usage.UsageSnapshot.AgentState;
import dev.turzx.usage.common.R;

/** Detail card for an agent row on the Agents tile, with an "Open on phone" action. */
public final class AgentActionActivity extends Activity {
    static final String EXTRA_TOOL = "tool";
    static final String EXTRA_TOPIC = "topic";
    static final String EXTRA_STATE = "state";
    static final String EXTRA_SINCE = "since";
    static final String EXTRA_OBSERVED_AT = "observed_at";
    static final String EXTRA_STALE = "stale";
    static final String EXTRA_MODEL = "model";
    static final String EXTRA_EFFORT = "effort";
    static final String EXTRA_ORCHESTRATOR = "orchestrator";
    static final String EXTRA_CONTEXT_PERCENT = "context_percent";
    static final String EXTRA_REMOTE_ID = "remote_id";

    private static final ExecutorService REMOTE_EXECUTOR = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "turzx-remote-open");
        thread.setDaemon(true);
        return thread;
    });

    record Spec(int toolLabel, String topic, AgentState state, long since, long observedAt,
                boolean stale, String model, String effort, boolean orchestrator,
                int contextPercent, String remoteId, String phoneUrl) {
        boolean hasSessionLink() {
            return !remoteId.isEmpty();
        }

        int destinationLabel() {
            if (toolLabel == R.string.codex) {
                return hasSessionLink() ? dev.turzx.usage.wear.R.string.watch_open_codex_thread
                        : dev.turzx.usage.wear.R.string.watch_open_codex_web;
            }
            if (hasSessionLink()) {
                return dev.turzx.usage.wear.R.string.watch_open_remote_session;
            }
            return toolLabel == R.string.antigravity
                    ? dev.turzx.usage.wear.R.string.watch_open_antigravity_web
                    : dev.turzx.usage.wear.R.string.watch_open_code_tab;
        }
    }

    private Spec spec;
    private Button openButton;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        showAgent(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        showAgent(intent);
    }

    private void showAgent(Intent intent) {
        spec = fromIntent(intent);
        if (spec == null) {
            finish();
            return;
        }
        setContentView(buildContent());
    }

    private static Spec fromIntent(Intent intent) {
        if (intent == null) {
            return null;
        }
        return resolveSpec(
                toolLabel(intent.getStringExtra(EXTRA_TOOL)),
                intent.getStringExtra(EXTRA_TOPIC),
                intent.getStringExtra(EXTRA_STATE),
                intent.getLongExtra(EXTRA_SINCE, 0L),
                intent.getLongExtra(EXTRA_OBSERVED_AT, 0L),
                intent.getBooleanExtra(EXTRA_STALE, false),
                intent.getStringExtra(EXTRA_MODEL),
                intent.getStringExtra(EXTRA_EFFORT),
                intent.getBooleanExtra(EXTRA_ORCHESTRATOR, false),
                intent.getIntExtra(EXTRA_CONTEXT_PERCENT, -1),
                intent.getStringExtra(EXTRA_REMOTE_ID),
                System.currentTimeMillis() / 1000);
    }

    /**
     * The tool's feed name, which the tile passes instead of the label's resource id: ids can move
     * when the app is updated, while the carousel still shows a tile the old version built.
     */
    static String toolName(int toolLabel) {
        return toolLabel == R.string.claude ? "claude" : toolLabel == R.string.codex ? "codex"
                : toolLabel == R.string.antigravity ? "agy" : "";
    }

    /** The label for {@link #toolName}, or 0 when unknown. */
    static int toolLabel(String name) {
        return switch (name == null ? "" : name) {
            case "claude" -> R.string.claude;
            case "codex" -> R.string.codex;
            case "agy" -> R.string.antigravity;
            default -> 0;
        };
    }

    static Spec resolveSpec(int toolLabel, String topic, String stateName, long since,
                            long observedAt, boolean stale, String model, String effort,
                            boolean orchestrator, int contextPercent, String remoteId, long nowSec) {
        String cleanRemoteId = Agent.sanitizeRemoteId(toolLabel, remoteId);
        String phoneUrl = Agent.phoneUrlFor(toolLabel, cleanRemoteId);
        if (phoneUrl == null) {
            return null;
        }
        AgentState parsedState = AgentState.UNKNOWN;
        if (stateName != null && !stateName.isEmpty()) {
            try {
                parsedState = AgentState.valueOf(stateName);
            } catch (IllegalArgumentException ignored) {
                parsedState = AgentState.UNKNOWN;
            }
        }
        int clampedContext = contextPercent < 0 ? -1 : Math.min(100, contextPercent);
        return new Spec(
                toolLabel,
                topic == null ? "" : topic,
                parsedState,
                since,
                observedAt > 0 ? observedAt : nowSec,
                stale,
                model == null ? "" : model,
                effort == null ? "" : effort,
                orchestrator,
                clampedContext,
                cleanRemoteId,
                phoneUrl);
    }

    private View buildContent() {
        var scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setVerticalScrollBarEnabled(true);
        scroll.setBackgroundColor(getColor(dev.turzx.usage.wear.R.color.page));
        scroll.setFocusable(true);
        scroll.setFocusableInTouchMode(true);

        var container = new LinearLayout(this);
        container.setOrientation(LinearLayout.VERTICAL);
        container.setGravity(Gravity.CENTER_HORIZONTAL);
        container.setPadding(dp(24), dp(24), dp(24), dp(34));

        int ink = WatchText.vendorInk(this, spec.toolLabel());
        int stateColor = getColor(spec.stale() ? R.color.agent_idle : spec.state().color);

        // Centered header: vendor logo + vendor name + state dot
        var header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER);
        int logoRes = logoResource(spec.toolLabel());
        if (logoRes != 0) {
            var logo = new ImageView(this);
            logo.setImageResource(logoRes);
            logo.setContentDescription(getString(spec.toolLabel()));
            header.addView(logo, new LinearLayout.LayoutParams(dp(20), dp(20)));
            header.addView(space(6, 0));
        }
        var vendorName = label(getString(spec.toolLabel()), 14, ink, false);
        header.addView(vendorName);
        header.addView(space(6, 0));
        var dot = new View(this);
        dot.setBackground(rounded(stateColor, 5));
        header.addView(dot, new LinearLayout.LayoutParams(dp(9), dp(9)));
        container.addView(header);

        // Topic
        String topicText = spec.topic().isEmpty() ? getString(spec.toolLabel()) : spec.topic();
        var topicView = label(topicText, 17, getColor(R.color.text_primary), true);
        topicView.setGravity(Gravity.CENTER);
        topicView.setMaxLines(3);
        topicView.setEllipsize(TextUtils.TruncateAt.END);
        topicView.setPadding(0, dp(8), 0, 0);
        container.addView(topicView);

        var agent = new Agent(spec.toolLabel(), spec.state(), spec.since(), 0L,
                spec.contextPercent(), spec.topic(), spec.model(), spec.effort(),
                spec.orchestrator(), spec.remoteId());

        // Status + elapsed
        if (spec.since() > 0) {
            int stateLabel = spec.stale()
                    ? dev.turzx.usage.wear.R.string.watch_agent_cached_title
                    : spec.state().label;
            String statusText = getString(dev.turzx.usage.wear.R.string.watch_agent_meta,
                    getString(stateLabel),
                    WatchText.elapsed(this, agent, spec.observedAt()));
            var statusView = label(statusText, 13, stateColor, false);
            statusView.setGravity(Gravity.CENTER);
            statusView.setSingleLine(true);
            statusView.setEllipsize(TextUtils.TruncateAt.END);
            statusView.setPadding(0, dp(4), 0, 0);
            container.addView(statusView);
        }

        // Model / effort line
        if (!spec.model().isEmpty()) {
            var modelView = label(spec.model(), 13, ink, false);
            var line = new android.text.SpannableStringBuilder(modelView.getText());
            if (spec.orchestrator()) {
                line.append(fork(modelView, ink));
            }
            modelView.setText(line.append(agent.effortTail(this, Agent.WATCH_DOT_SCALE, false)));
            modelView.setContentDescription(agent.modelDescription(this));
            modelView.setGravity(Gravity.CENTER);
            modelView.setSingleLine(true);
            modelView.setEllipsize(TextUtils.TruncateAt.END);
            modelView.setPadding(0, dp(2), 0, 0);
            container.addView(modelView);
        }

        // Compact context bar
        if (spec.contextPercent() >= 0) {
            int fill = spec.contextPercent() >= 85
                    ? getColor(R.color.agent_waiting)
                    : getColor(WatchText.vendorColor(spec.toolLabel()));
            var bar = new Bar(this, spec.contextPercent(), fill);
            bar.setContentDescription(getString(
                    dev.turzx.usage.wear.R.string.watch_context_description,
                    spec.contextPercent()));
            var barLp = new LinearLayout.LayoutParams(dp(48), dp(6));
            barLp.gravity = Gravity.CENTER_HORIZONTAL;
            barLp.topMargin = dp(6);
            container.addView(bar, barLp);
        }

        // Primary "Open on phone" pill button
        openButton = new Button(this);
        openButton.setAllCaps(false);
        openButton.setText(dev.turzx.usage.wear.R.string.watch_open_on_phone);
        openButton.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        openButton.setTextColor(getColor(R.color.page));
        openButton.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        openButton.setMinimumHeight(dp(48));
        openButton.setMinHeight(dp(48));
        openButton.setPadding(dp(16), dp(10), dp(16), dp(10));
        openButton.setBackground(rounded(getColor(WatchText.vendorColor(spec.toolLabel())), 24));
        openButton.setOnClickListener(view -> launchOnPhone());
        var buttonLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        buttonLp.topMargin = dp(14);
        container.addView(openButton, buttonLp);

        // Subtle caption below button
        var caption = label(getString(spec.destinationLabel()), 12, getColor(R.color.text_secondary), false);
        caption.setGravity(Gravity.CENTER);
        caption.setPadding(0, dp(8), 0, 0);
        container.addView(caption);

        scroll.addView(container);
        scroll.requestFocus();
        return scroll;
    }

    private void launchOnPhone() {
        Spec selected = spec;
        openButton.setEnabled(false);
        openButton.setText(dev.turzx.usage.wear.R.string.watch_opening_on_phone);
        String tool = toolName(selected.toolLabel());
        boolean sessionLink = selected.hasSessionLink();
        EventLog.log(this, "watch", "agent.open_phone", "tool", tool, "session_link", sessionLink);

        Intent remote = new Intent(Intent.ACTION_VIEW)
                .addCategory(Intent.CATEGORY_BROWSABLE)
                .setData(Uri.parse(selected.phoneUrl()));
        ListenableFuture<Void> future = new RemoteActivityHelper(getApplicationContext(), REMOTE_EXECUTOR)
                .startRemoteActivity(remote, null);
        future.addListener(() -> {
            if (spec != selected || isFinishing() || isDestroyed()) {
                return;
            }
            try {
                future.get();
                EventLog.log(this, "watch", "agent.open_phone.ok", "tool", tool, "session_link", sessionLink);
                new ConfirmationOverlay()
                        .setType(ConfirmationOverlay.OPEN_ON_PHONE_ANIMATION)
                        .setMessage(getString(dev.turzx.usage.wear.R.string.watch_open_on_phone))
                        .setOnAnimationFinishedListener(this::finish)
                        .showOn(this);
            } catch (InterruptedException interrupted) {
                Thread.currentThread().interrupt();
                EventLog.log(this, "watch", "agent.open_phone.fail", "tool", tool, "session_link", sessionLink,
                        "error", "InterruptedException");
                resetOpenButton();
            } catch (ExecutionException error) {
                Throwable cause = error.getCause() != null ? error.getCause() : error;
                EventLog.log(this, "watch", "agent.open_phone.fail", "tool", tool, "session_link", sessionLink,
                        "error", cause.getClass().getSimpleName());
                new ConfirmationOverlay()
                        .setType(ConfirmationOverlay.FAILURE_ANIMATION)
                        .setMessage(getString(dev.turzx.usage.wear.R.string.watch_phone_unavailable))
                        .setOnAnimationFinishedListener(this::resetOpenButton)
                        .showOn(this);
            }
        }, getMainExecutor());
    }

    private void resetOpenButton() {
        if (isFinishing() || isDestroyed() || openButton == null) {
            return;
        }
        openButton.setEnabled(true);
        openButton.setText(dev.turzx.usage.wear.R.string.watch_open_on_phone);
    }

    private static int logoResource(int name) {
        if (name == R.string.claude) {
            return R.drawable.logo_claude;
        }
        if (name == R.string.codex) {
            return R.drawable.logo_codex;
        }
        return name == R.string.antigravity ? R.drawable.logo_agy : 0;
    }

    private GradientDrawable rounded(int color, int radiusDp) {
        var background = new GradientDrawable();
        background.setColor(color);
        background.setCornerRadius(dp(radiusDp));
        return background;
    }

    private CharSequence fork(TextView textView, int color) {
        var fork = getDrawable(R.drawable.ic_fork).mutate();
        fork.setTint(color);
        var caps = new android.graphics.Rect();
        textView.getPaint().getTextBounds("H", 0, 1, caps);
        int height = caps.height();
        fork.setBounds(0, 0, Math.round(height * 750f / 876f), height);
        var text = new android.text.SpannableString("\u2005\uFFFC");
        text.setSpan(new android.text.style.ImageSpan(fork, android.text.style.DynamicDrawableSpan.ALIGN_BASELINE),
                1, 2, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return text;
    }

    private TextView label(String value, int sizeSp, int color, boolean bold) {
        var view = new TextView(this);
        view.setText(value);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp);
        view.setTextColor(color);
        view.setTypeface(Typeface.DEFAULT, bold ? Typeface.BOLD : Typeface.NORMAL);
        return view;
    }

    private View space(int widthDp, int heightDp) {
        var v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(widthDp), dp(heightDp)));
        return v;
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
