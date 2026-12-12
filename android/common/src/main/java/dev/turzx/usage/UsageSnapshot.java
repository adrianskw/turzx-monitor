package dev.turzx.usage;

import android.content.Context;
import android.graphics.Typeface;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.style.RelativeSizeSpan;
import android.text.style.StyleSpan;

import dev.turzx.usage.common.R;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

final class UsageSnapshot {
    private static final Pattern CLAUDE_MODEL = Pattern.compile(
            "^(?:claude-)?(opus|sonnet|haiku)[- ](\\d+)(?:[.-](\\d{1,4}))?(?:-\\d{8})?$",
            Pattern.CASE_INSENSITIVE);
    private static final Pattern REMOTE_ID = Pattern.compile("^[A-Za-z0-9_-]{1,128}$");
    private static final Pattern CODEX_THREAD_ID = Pattern.compile(
            "[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}");
    private static final String CLAUDE_CODE_URL = "https://claude.ai/code";
    private static final String CODEX_WEB_URL = "https://chatgpt.com/codex";
    private static final String ANTIGRAVITY_WEB_URL = "https://antigravity.google.com/";
    record Quota(int label, int usedPercent, int fixedMinutes, long resetAt, int pacePercent) {
        boolean resetDue(long now) {
            return resetAt > 0 && resetAt <= now;
        }

        /** Two digits at most, as on the desktop. The bar uses the actual percentage. */
        int shownPercent() {
            return Math.max(0, Math.min(99, usedPercent));
        }

        int percentTextColor() {
            return usedPercent >= 100 ? R.color.quota_exhausted : R.color.text_primary;
        }

        /**
         * Whole minutes left, rounded down as on the desktop: a window reads "4h59m" and "6d23h" the
         * moment it starts; only an unstarted one shows its full length.
         */
        int minutesUntilReset(long now) {
            return resetAt > 0 ? (int) Math.max(0, (resetAt - now) / 60) : fixedMinutes;
        }
    }

    record Provider(int name, int color, Quota shortWindow, Quota weeklyWindow, Quota argon,
                    int savedResets, long nextExpiryAt, boolean stale) {}

    enum AgentState {
        WAITING(R.string.agent_waiting, R.color.agent_waiting),
        WORKING(R.string.agent_working, R.color.agent_working),
        IDLE(R.string.agent_idle, R.color.agent_idle),
        UNKNOWN(R.string.agent_unknown_status, R.color.agent_idle);

        final int label;
        final int color;

        AgentState(int label, int color) {
            this.label = label;
            this.color = color;
        }

        static AgentState fromWire(String state) {
            return switch (state) {
                case "possibly_waiting" -> WAITING;
                case "working" -> WORKING;
                case "idle" -> IDLE;
                default -> UNKNOWN;
            };
        }
    }

    /**
     * An agent session. {@code orchestrator} is Antigravity's orchestrator mode: the surfaces
     * draw a fork (ic_fork) after the model, then the effort tail: "4 Neon ⑂ • high".
     */
    record Agent(int toolLabel, AgentState state, long since, long contextTokens,
                 int contextPercent, String topic, String model, String effort,
                 boolean orchestrator, String remoteId) {
        /**
         * The dot between model and effort is a bullet. The watch's font draws it large, so it is
         * set at this size there (a scaled-up middle dot would ride high instead); the phone's
         * font draws it small, so the app sets it bold (with its own effort_tail spacing).
         */
        static final float WATCH_DOT_SCALE = 0.8f;

        static String sanitizeRemoteId(int toolLabel, String raw) {
            if (raw == null) {
                return "";
            }
            if (toolLabel == R.string.codex) {
                return CODEX_THREAD_ID.matcher(raw).matches() ? raw : "";
            }
            return toolLabel == R.string.claude && REMOTE_ID.matcher(raw).matches() ? raw : "";
        }

        static String phoneUrlFor(int toolLabel, String remoteId) {
            if (toolLabel == R.string.claude) {
                String clean = sanitizeRemoteId(toolLabel, remoteId);
                return clean.isEmpty() ? CLAUDE_CODE_URL : CLAUDE_CODE_URL + "/" + clean;
            }
            if (toolLabel == R.string.codex) {
                String thread = sanitizeRemoteId(toolLabel, remoteId);
                return thread.isEmpty() ? CODEX_WEB_URL : "codex://threads/" + thread;
            }
            return toolLabel == R.string.antigravity ? ANTIGRAVITY_WEB_URL : null;
        }

        String phoneUrl() {
            return phoneUrlFor(toolLabel, remoteId);
        }

        /** " • high" after the model (and its fork), the bullet at dotScale; "" without an effort. */
        CharSequence effortTail(Context context, float dotScale, boolean boldDot) {
            if (model.isEmpty() || effort.isEmpty()) {
                return "";
            }
            var tail = new SpannableString(context.getString(R.string.effort_tail, effort));
            int dot = tail.toString().indexOf('•');
            if (dot >= 0 && dotScale != 1f) {
                tail.setSpan(new RelativeSizeSpan(dotScale), dot, dot + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            if (dot >= 0 && boldDot) {
                tail.setSpan(new StyleSpan(Typeface.BOLD), dot, dot + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            return tail;
        }

        /** The model line as TalkBack should say it: "4 Neon orchestrator, high", "Opus 5.5, high". */
        String modelDescription(Context context) {
            String line = orchestrator && !model.isEmpty()
                    ? context.getString(R.string.model_orchestrator_description, model) : model;
            return model.isEmpty() || effort.isEmpty() ? line
                    : context.getString(R.string.model_effort_description, line, effort);
        }

        long elapsedMinutes(long now) {
            return Math.max(0, now - since) / 60;
        }
    }

    record AgentCounts(int working, int waiting, int idle) {}

    final String epoch;
    final long rev;
    final long sample;
    private final String waitingKey;
    final List<Provider> providers;
    final List<Agent> agents;
    final int agentCount;
    final long agentObservedAt;
    final boolean agentsStale;
    final AgentCounts agentCounts;

    private UsageSnapshot(String epoch, long rev, long sample, String waitingKey, List<Provider> providers, List<Agent> agents,
                          int agentCount, long agentObservedAt, boolean agentsStale, AgentCounts agentCounts) {
        this.epoch = epoch;
        this.rev = rev;
        this.sample = sample;
        this.waitingKey = waitingKey;
        this.providers = providers;
        this.agents = agents;
        this.agentCount = agentCount;
        this.agentObservedAt = agentObservedAt;
        this.agentsStale = agentsStale;
        this.agentCounts = agentCounts;
    }

    static UsageSnapshot sample() {
        long t = System.currentTimeMillis() / 1000;
        return new UsageSnapshot("", -1L, -1L, "", Arrays.asList(
                new Provider(R.string.claude, R.color.claude,
                        new Quota(R.string.short_window, 43, 162, 0, 46),
                        new Quota(R.string.weekly_window, 31, 6_120, 0, 41),
                        null, 1, t + 18 * 3_600, false),
                new Provider(R.string.codex, R.color.codex,
                        new Quota(R.string.short_window, 26, 77, 0, 75),
                        new Quota(R.string.weekly_window, 54, 3_600, 0, 49),
                        null, 3, t + 12 * 86_400, false),
                new Provider(R.string.antigravity, R.color.gemini,
                        new Quota(R.string.short_window, 18, 192, 0, 36),
                        new Quota(R.string.weekly_window, 26, 3_120, 0, 57),
                        null, 0, 0, false)
        ), Arrays.asList(
                new Agent(R.string.codex, AgentState.WORKING, t - 240, 84_000,
                        38, "Dashboard layout", "6.2 Astra", "xhigh", false, ""),
                new Agent(R.string.antigravity, AgentState.IDLE, t - 1_500, 52_000,
                        26, "Release notes", "4 Neon", "high", true, "")
        ), 2, t, false, new AgentCounts(1, 0, 1));
    }

    static UsageSnapshot parse(String json) throws JSONException {
        JSONObject root = new JSONObject(json);
        if (root.getInt("version") != 1) {
            throw new JSONException("Unsupported snapshot format");
        }

        String epoch = root.isNull("epoch") ? "" : root.optString("epoch", "");
        long rev = root.has("rev") && !root.isNull("rev") ? root.optLong("rev", -1L) : -1L;

        long sample = root.optLong("sample", -1L);
        JSONArray rows = root.getJSONArray("usage");
        List<Provider> providers = new ArrayList<>();
        addProvider(providers, rows, "claude", R.string.claude, R.color.claude);
        addProvider(providers, rows, "codex", R.string.codex, R.color.codex);
        addProvider(providers, rows, "agy", R.string.antigravity, R.color.gemini);

        List<Agent> agents = new ArrayList<>();
        JSONObject activity = root.optJSONObject("agents");
        if (activity == null) {
            return new UsageSnapshot(epoch, rev, sample, "", providers, agents, 0, 0, false, new AgentCounts(0, 0, 0));
        }
        int[] counts = new int[AgentState.values().length];
        JSONArray sessions = activity.getJSONArray("sessions");
        for (int i = 0; i < Math.min(50, sessions.length()); i++) {
            JSONObject session = sessions.getJSONObject(i);
            int tool = switch (session.getString("tool")) {
                case "claude" -> R.string.claude;
                case "codex" -> R.string.codex;
                case "agy" -> R.string.antigravity;
                default -> R.string.unknown_agent;
            };
            AgentState state = AgentState.fromWire(session.getString("status"));
            counts[state.ordinal()]++;
            agents.add(new Agent(tool, state, session.getLong("since"), session.optLong("context_tokens"),
                    Math.max(-1, Math.min(100, session.optInt("context_percent", -1))),
                    session.isNull("topic") ? "" : session.optString("topic"),
                    modelLabel(session.isNull("model") ? "" : session.optString("model")),
                    session.isNull("effort") ? "" : session.optString("effort"),
                    session.optBoolean("orchestrator"),
                    Agent.sanitizeRemoteId(tool,
                            session.isNull("remote_id") ? "" : session.optString("remote_id", ""))));
        }
        AgentCounts summary = new AgentCounts(
                activity.optInt("working", counts[AgentState.WORKING.ordinal()]),
                activity.optInt("possibly_waiting", counts[AgentState.WAITING.ordinal()]),
                activity.optInt("idle", counts[AgentState.IDLE.ordinal()]));
        // The key is null when nothing waits; Android's optString would read that as "null".
        String waitingKey = activity.isNull("waiting_key") ? "" : activity.optString("waiting_key", "");
        return new UsageSnapshot(epoch, rev, sample, waitingKey,
                providers, agents, activity.getInt("session_count"),
                activity.optLong("observed_at"), activity.optBoolean("stale"), summary);
    }

    boolean hasWaiting() {
        return !agentsStale && agentCounts.waiting() > 0;
    }

    /** Compare a polled or pushed reply with the cache. Cursors only apply within an epoch. */
    boolean isOlderThan(String cachedEpoch, long cachedSample, long cachedRev,
                        boolean requestStartedEarlier, boolean replyReceivedEarlier) {
        if (!epoch.equals(cachedEpoch)) {
            return requestStartedEarlier;
        }
        if (sample >= 0 && cachedSample >= 0) {
            return sample <= cachedSample;
        }
        return rev < cachedRev || (rev == cachedRev && replyReceivedEarlier);
    }

    /** Whether the watch's agent list differs between two readings (null: none). */
    static boolean agentsDiffer(UsageSnapshot before, UsageSnapshot after) {
        return !(before == null ? "" : before.watchAgentsSignature())
                .equals(after == null ? "" : after.watchAgentsSignature());
    }

    /** Whether the usage shown differs between two readings (null: none; none twice is none). */
    static boolean usageDiffers(UsageSnapshot before, UsageSnapshot after, long nowSec) {
        if (before == null || after == null) {
            return before != after;
        }
        return after.usageChangedFrom(before, nowSec);
    }

    boolean usageChangedFrom(UsageSnapshot prev, long nowSec) {
        if (prev == null || providers.size() != prev.providers.size()) {
            return true;
        }
        for (int i = 0; i < providers.size(); i++) {
            Provider a = providers.get(i);
            Provider b = prev.providers.get(i);
            if (a.name() != b.name() || a.stale() != b.stale() || a.savedResets() != b.savedResets()) {
                return true;
            }
            if ((a.nextExpiryAt() == 0) != (b.nextExpiryAt() == 0)
                    || Math.abs(a.nextExpiryAt() - b.nextExpiryAt()) > 1800) {
                return true;
            }
            if (quotaChanged(a.shortWindow(), b.shortWindow(), nowSec)
                    || quotaChanged(a.weeklyWindow(), b.weeklyWindow(), nowSec)
                    || quotaChanged(a.argon(), b.argon(), nowSec)) {
                return true;
            }
        }
        return false;
    }

    private static boolean quotaChanged(Quota a, Quota b, long nowSec) {
        if ((a == null) != (b == null)) {
            return true;
        }
        if (a == null) {
            return false;
        }
        boolean aUnstarted = a.fixedMinutes() >= 0;
        boolean bUnstarted = b.fixedMinutes() >= 0;
        if (a.usedPercent() != b.usedPercent()
                || a.pacePercent() != b.pacePercent()
                || aUnstarted != bUnstarted
                || a.resetDue(nowSec) != b.resetDue(nowSec)) {
            return true;
        }
        return (a.resetAt() == 0) != (b.resetAt() == 0)
                || Math.abs(a.resetAt() - b.resetAt()) > 180;
    }

    String watchAgentsSignature() {
        List<String> rows = new ArrayList<>(agents.size());
        for (Agent a : agents) {
            rows.add(a.state().ordinal() + "|" + a.toolLabel() + "|" + a.topic() + "|" + a.model() + "|"
                    + a.effort() + "|" + a.orchestrator() + "|" + a.remoteId());
        }
        rows.sort(String::compareTo);
        return (agentsStale ? "stale" : "live") + ":" + agentCount + ":"
                + agentCounts.working() + "/" + agentCounts.waiting() + "/" + agentCounts.idle()
                + ":" + String.join(";", rows);
    }

    String waitingSignature() {
        if (agentsStale || agentCounts.waiting() == 0) {
            return agentsStale ? "stale" : "0";
        }
        List<String> rows = new ArrayList<>();
        for (Agent a : agents) {
            if (a.state() == AgentState.WAITING) {
                rows.add(a.toolLabel() + "|" + a.topic() + "|" + a.model());
            }
        }
        rows.sort(String::compareTo);
        return "live:" + agentCounts.waiting() + ":" + waitingKey + ":" + String.join(";", rows);
    }

    private static String modelLabel(String model) {
        // Models go by version and name, without the vendor, as Claude's do: "gpt-6.2-astra" ->
        // "6.2 Astra", "gemini-4-hydrogen" -> "4 Hydrogen". Antigravity's orchestrator mode arrives
        // as its planner ("gemini-4-neon") with "orchestrator": true beside the effort.
        String base = model.replaceAll("(?i)\\[1m\\]$", "");
        boolean vendor = base.startsWith("gpt-") || base.startsWith("gemini-");
        if (vendor) {
            var label = new StringBuilder();
            for (String word : base.substring(base.indexOf('-') + 1).split("-")) {
                if (!word.isEmpty()) {
                    label.append(label.length() == 0 ? "" : " ")
                            .append(word.substring(0, 1).toUpperCase(Locale.ROOT)).append(word.substring(1));
                }
            }
            return label.toString();
        }
        Matcher claude = CLAUDE_MODEL.matcher(base);
        if (claude.matches()) {
            String family = claude.group(1);
            String major = claude.group(2);
            String minor = claude.group(3);
            String name = family.substring(0, 1).toUpperCase(Locale.ROOT)
                    + family.substring(1).toLowerCase(Locale.ROOT)
                    + " " + major;
            return minor != null ? name + "." + minor : name;
        }
        return base;
    }

    private static void addProvider(List<Provider> providers, JSONArray rows, String id,
                                    int name, int color) throws JSONException {
        for (int i = 0; i < rows.length(); i++) {
            JSONObject row = rows.getJSONObject(i);
            if (!id.equals(row.getString("id"))) {
                continue;
            }
            JSONObject reset = row.optJSONObject("saved_resets");
            providers.add(new Provider(name, color,
                    quota(row.optJSONObject("short"), R.string.short_window, 5 * 60),
                    quota(row.optJSONObject("weekly"), R.string.weekly_window, 7 * 24 * 60),
                    quota(row.optJSONObject("argon"), R.string.argon, 7 * 24 * 60),
                    reset == null ? 0 : reset.optInt("available"),
                    reset == null ? 0 : reset.optLong("next_expiry_at"),
                    row.optBoolean("stale", true)));
            return;
        }
    }

    private static Quota quota(JSONObject quota, int label, int windowMinutes) throws JSONException {
        if (quota == null) {
            return null;
        }
        int percent = quota.getInt("used_percent");
        int pace = quota.optInt("pace_percent", -1);
        return new Quota(label, Math.max(0, Math.min(percent, 100)),
                quota.optBoolean("unstarted") ? windowMinutes : -1,
                quota.optLong("reset_at"), Math.max(-1, Math.min(pace, 100)));
    }
}
