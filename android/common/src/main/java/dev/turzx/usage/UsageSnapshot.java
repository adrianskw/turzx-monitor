package dev.turzx.usage;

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
            "^(opus|sonnet|haiku)[- ](\\d+)[.-](\\d+)(?:-\\d{8})?$", Pattern.CASE_INSENSITIVE);
    record Quota(int label, int usedPercent, int fixedMinutes, long resetAt, int pacePercent) {
        boolean resetDue(long now) {
            return resetAt > 0 && resetAt <= now;
        }

        /** Two digits at most, as on the desktop: a spent quota reads 99%, and the bar shows the rest. */
        int shownPercent() {
            return Math.max(0, Math.min(99, usedPercent));
        }

        int minutesUntilReset(long now) {
            return resetAt > 0 ? (int) Math.max(0, (resetAt - now + 59) / 60) : fixedMinutes;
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

    record Agent(int toolLabel, AgentState state, long since, long contextTokens,
                 int contextPercent, String topic, String model, String effort) {
        long elapsedMinutes(long now) {
            return Math.max(0, now - since) / 60;
        }
    }

    record AgentCounts(int working, int waiting, int idle) {}

    final List<Provider> providers;
    final List<Agent> agents;
    final int agentCount;
    final long agentObservedAt;
    final boolean agentsStale;
    final AgentCounts agentCounts;

    private UsageSnapshot(List<Provider> providers, List<Agent> agents,
                          int agentCount, long agentObservedAt, boolean agentsStale, AgentCounts agentCounts) {
        this.providers = providers;
        this.agents = agents;
        this.agentCount = agentCount;
        this.agentObservedAt = agentObservedAt;
        this.agentsStale = agentsStale;
        this.agentCounts = agentCounts;
    }

    static UsageSnapshot sample() {
        long t = System.currentTimeMillis() / 1000;
        return new UsageSnapshot(Arrays.asList(
                new Provider(R.string.claude, R.color.claude,
                        new Quota(R.string.short_window, 43, 162, 0, 46),
                        new Quota(R.string.weekly_window, 31, 6_120, 0, 41),
                        null, 0, 0, false),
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
                        38, "Dashboard layout", "", "")
        ), 1, t, false, new AgentCounts(1, 0, 0));
    }

    static UsageSnapshot parse(String json) throws JSONException {
        JSONObject root = new JSONObject(json);
        if (root.getInt("version") != 1) {
            throw new JSONException("Unsupported snapshot format");
        }

        JSONArray rows = root.getJSONArray("usage");
        List<Provider> providers = new ArrayList<>();
        addProvider(providers, rows, "claude", R.string.claude, R.color.claude);
        addProvider(providers, rows, "codex", R.string.codex, R.color.codex);
        addProvider(providers, rows, "agy", R.string.antigravity, R.color.gemini);

        List<Agent> agents = new ArrayList<>();
        JSONObject activity = root.optJSONObject("agents");
        if (activity == null) {
            return new UsageSnapshot(providers, agents, 0, 0, false, new AgentCounts(0, 0, 0));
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
                    session.isNull("effort") ? "" : session.optString("effort")));
        }
        AgentCounts summary = new AgentCounts(
                activity.optInt("working", counts[AgentState.WORKING.ordinal()]),
                activity.optInt("possibly_waiting", counts[AgentState.WAITING.ordinal()]),
                activity.optInt("idle", counts[AgentState.IDLE.ordinal()]));
        return new UsageSnapshot(providers, agents, activity.getInt("session_count"),
                activity.optLong("observed_at"), activity.optBoolean("stale"), summary);
    }

    private static String modelLabel(String model) {
        if (model.startsWith("gpt-")) {
            return "GPT-" + model.substring(4);
        }
        if (model.startsWith("gemini-")) { // "gemini-3.8-flash" -> "Gemini 3.8 Flash"
            var label = new StringBuilder();
            for (String word : model.split("-")) {
                if (!word.isEmpty()) {
                    label.append(label.length() == 0 ? "" : " ")
                            .append(word.substring(0, 1).toUpperCase(Locale.ROOT)).append(word.substring(1));
                }
            }
            return label.toString();
        }
        Matcher claude = CLAUDE_MODEL.matcher(model);
        if (claude.matches()) {
            String family = claude.group(1);
            return family.substring(0, 1).toUpperCase(Locale.ROOT) + family.substring(1)
                    + " " + claude.group(2) + "." + claude.group(3);
        }
        return model;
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
