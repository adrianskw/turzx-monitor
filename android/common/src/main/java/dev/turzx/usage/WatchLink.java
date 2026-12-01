package dev.turzx.usage;

final class WatchLink {
    static final String SNAPSHOT_PATH = "/turzx/watch/v1/snapshot";
    static final String REFRESH_PATH = "/turzx/watch/v1/refresh";
    /** A refresh message's one-byte payload: an explicit tap, rather than a background request. */
    static final byte REFRESH_TAP = 1;
    /** A watch tile became visible with a stale reading and wants a user-triggered refresh. */
    static final byte REFRESH_VIEW = 2;
    static final String BODY = "body";
    static final String FETCHED_AT = "fetched_at";
    static final String MAX_AGE = "max_age";
    static final String WAITING_MAX_AGE = "waiting_max_age";
    static final String EPOCH = "epoch";
    static final String REVISION = "rev";
    static final String ACK = "ack";
    static final String FAILED = "failed";
    static final String STATE = "state";
    static final String CONNECTED = "connected";
    static final String UNPAIRED = "unpaired";
    static final String PAUSED = "paused";

    private WatchLink() {}
}
