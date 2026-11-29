package dev.turzx.usage;

/** "1 waiting" or "2 working"; empty while every session is idle. */
public final class AgentsComplication extends AgentComplication {
    @Override
    boolean waitingOnly() {
        return false;
    }
}
