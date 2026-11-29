package dev.turzx.usage;

/** "Codex waiting" only while an agent is stopped on a prompt; empty otherwise. */
public final class WaitingComplication extends AgentComplication {
    @Override
    boolean waitingOnly() {
        return true;
    }
}
